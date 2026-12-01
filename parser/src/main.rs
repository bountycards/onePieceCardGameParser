use serde::{Deserialize, Serialize};
use scraper::{Html, Selector, ElementRef};
use std::{fs, collections::{HashMap, HashSet}, sync::LazyLock, time::Duration, cmp::Ordering};
use reqwest::Client;
use regex::Regex;
use serde_json::json;
use html_escape::decode_html_entities;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Hash, Ord, PartialOrd)]
enum CardType {
    LEADER,
    STAGE,
    EVENT,
    CHARACTER,
    // A type the parser doesn't know yet, kept as the site writes it
    #[serde(untagged)]
    Other(String),
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Hash, Ord, PartialOrd)]
enum Rarity {
    #[serde(rename = "C")]
    Common,
    #[serde(rename = "UC")]
    Uncommon,
    #[serde(rename = "R")]
    Rare,
    #[serde(rename = "SR")]
    SuperRare,
    #[serde(rename = "L")]
    Leader,
    #[serde(rename = "SP CARD")]
    SpecialCard,
    #[serde(rename = "SEC")]
    SecretRare,
    #[serde(rename = "P")]
    Promo,
    #[serde(rename = "TR")]
    TreasureRare,
    // A rarity the parser doesn't know yet, kept as the site writes it
    #[serde(untagged)]
    Other(String),
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Color {
    Red,
    Blue,
    Green,
    Yellow,
    Black,
    Purple,
}

// Keywords listed in card_effects when the effect text contains them
const EFFECT_KEYWORDS: &[&str] = &[
    "[Activate: Main]",
    "[Banish]",
    "[Blocker]",
    "[Counter]",
    "[DON!! x1]",
    "[DON!! x2]",
    "[DON!! x3]",
    "[Double Attack]",
    "[End of Your Turn]",
    "[Main]",
    "[On Block]",
    "[On K.O.]",
    "[On Play]",
    "[On Your Opponent's Attack]",
    "[Once Per Turn]",
    "[Opponent's Turn]",
    "[Rush]",
    "[Rush: Character]",
    "[Trigger]",
    "[Unblockable]",
    "[When Attacking]",
    "[Your Turn]",
];

// Card attributes, which effect text names in angle brackets: "<Slash>"
const ATTRIBUTES: &[&str] = &["Slash", "Strike", "Ranged", "Special", "Wisdom"];

#[derive(Debug, Serialize, Deserialize, Clone, Eq)]
struct Card {
    card_name: String,
    card_number: String,
    rarity: Rarity,
    is_alternate_art: bool,
    card_type: CardType,
    image_url: String,
    life: String,
    cost: String,
    attributes: Vec<String>,
    power: String,
    counter: String,
    block_icon: String,
    colors: Vec<Color>,
    types: Vec<String>,
    effects: Option<String>,
    card_effects: Vec<String>,
    card_sets: String,
    image_name: String,
}

impl PartialEq for Card {
    fn eq(&self, other: &Self) -> bool {
        self.card_sets == other.card_sets && self.card_number == other.card_number
    }
}

impl PartialOrd for Card {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Card {
    fn cmp(&self, other: &Self) -> Ordering {
        // Extract set information
        let self_set_info = extract_set_info(&self.card_sets);
        let other_set_info = extract_set_info(&other.card_sets);

        // Compare set types first
        match compare_set_types(&self_set_info.set_type, &other_set_info.set_type) {
            Ordering::Equal => {
                // If set types are equal, compare set numbers
                match self_set_info.set_number.cmp(&other_set_info.set_number) {
                    Ordering::Equal => {
                        // If set numbers are equal, compare card numbers
                        let (self_prefix, self_num) = split_card_number(&self.card_number);
                        let (other_prefix, other_num) = split_card_number(&other.card_number);
                        
                        match self_prefix.cmp(&other_prefix) {
                            Ordering::Equal => self_num.cmp(&other_num),
                            ordering => ordering,
                        }
                    },
                    ordering => ordering,
                }
            },
            ordering => ordering,
        }
    }
}

#[derive(Debug)]
struct SetInfo {
    set_type: String,
    set_number: i32,
}

// The first set code in brackets, whatever its prefix: "[OP-01]", "[ST-30]",
// "[PRB-02]", "[OP-15-EB04]"
static SET_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([A-Z]+)-(\d+)").unwrap());

fn extract_set_info(card_sets: &str) -> SetInfo {
    if let Some(captures) = SET_CODE.captures(card_sets) {
        SetInfo {
            set_type: captures[1].to_string(),
            set_number: captures[2].parse::<i32>().unwrap_or(999), // Default high number for parsing errors
        }
    } else {
        // If no pattern found, use a default for alphabetical sorting
        SetInfo {
            set_type: "ZZZ".to_string(), // Put at the end
            set_number: 999,
        }
    }
}

fn compare_set_types(type1: &str, type2: &str) -> Ordering {
    // Define priority order for set types
    let priority = |set_type: &str| {
        match set_type {
            "OP" => 0,
            "ST" => 1,
            "P" => 2,
            "EB" => 3,
            "PRB" => 4,
            "PEB" => 5,
            "ZZZ" => 999, // For sets that don't match any pattern
            _ => 500, // For any other prefixes
        }
    };

    let p1 = priority(type1);
    let p2 = priority(type2);

    // Unlisted prefixes share a priority; keep each one's sets together
    p1.cmp(&p2).then_with(|| type1.cmp(type2))
}

// Helper function to split card numbers like "ST01-001" into ("ST01-", 1)
fn split_card_number(card_number: &str) -> (String, i32) {
    let numeric_part_start = card_number
        .chars()
        .position(|c| c.is_ascii_digit())
        .unwrap_or(0);
    
    let (prefix, number_str) = card_number.split_at(numeric_part_start);
    
    // Find where the last numeric part begins
    let last_dash = number_str.rfind('-').unwrap_or(0);
    let final_number = if last_dash > 0 {
        &number_str[last_dash + 1..]
    } else {
        number_str
    };
    
    // Extract just the numbers, defaulting to 0 if parsing fails
    let number = final_number
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse::<i32>()
        .unwrap_or(0);
    
    // Construct the prefix including everything up to the final number
    let full_prefix = if last_dash > 0 {
        format!("{}{}-", prefix, &number_str[..last_dash])
    } else {
        prefix.to_string()
    };
    
    (full_prefix, number)
}

#[derive(Debug)]
struct CardSource {
    url: String,
    colors: Vec<&'static str>,
    region: &'static str,
    image_base: &'static str,
    // Used for images the main image host doesn't have
    fallback_image_base: Option<&'static str>,
}

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:122.0) Gecko/20100101 Firefox/122.0";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sources = vec![
        CardSource {
            url: "https://en.onepiece-cardgame.com/cardlist/".to_string(),
            colors: vec!["Red", "Green", "Blue", "Purple", "Black", "Yellow"],
            region: "en",
            image_base: "https://en.onepiece-cardgame.com/images/cardlist/card/",
            fallback_image_base: None,
        },
        CardSource {
            url: "https://asia-en.onepiece-cardgame.com/cardlist/".to_string(),
            colors: vec!["Red", "Green", "Blue", "Purple", "Black", "Yellow"],
            region: "jp",
            // Japanese art, from the Japanese site
            image_base: "https://onepiece-cardgame.com/images/cardlist/card/",
            // Some cards listed here have no image on the Japanese site
            fallback_image_base: Some("https://asia-en.onepiece-cardgame.com/images/cardlist/card/"),
        },
    ];

    let client = Client::new();
    fs::create_dir_all("input")?;

    for source in sources {
        let output_dir = format!("../json/{}", source.region);
        let saved_cards = load_existing_cards_from_output(&output_dir)?;
        let mut cards = Vec::new();

        for color in source.colors {
            println!("Fetching {} cards...", color);
            
            let form_data = [
                ("freewords", ""),
                ("series", ""),
                ("colors[]", color),
            ];

            let response = client
                .post(&source.url)
                .form(&form_data)
                .header("User-Agent", USER_AGENT)
                .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8")
                .header("Accept-Language", "en-GB,en;q=0.9")
                .header("Accept-Encoding", "gzip, deflate, br")
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header("DNT", "1")
                .header("Connection", "keep-alive")
                .header("Upgrade-Insecure-Requests", "1")
                .send()
                .await?
                .error_for_status()?;

            let html_content = response.text().await?;
            
            // Save the HTML file
            let filename = format!("input/cardlist-{}-{}.html", color.to_lowercase(), source.region);
            fs::write(&filename, &html_content)?;
            
            cards.extend(parse_cards(&html_content, source.image_base)?);

            // Be nice to the server
            tokio::time::sleep(Duration::from_secs(2)).await;
        }

        fix_site_errors(&mut cards, source.region);

        if let Some(fallback_image_base) = source.fallback_image_base {
            use_fallback_images(&client, &mut cards, &saved_cards, fallback_image_base).await?;
        }

        check_card_sets_found(&cards, source.region)?;
        save_output(&output_dir, merge_cards(saved_cards, cards))?;
    }

    Ok(())
}

// Mistakes on the card list pages, corrected here until the site fixes them.
// Each one only applies while the site still shows the wrong values.
fn fix_site_errors(cards: &mut [Card], region: &str) {
    for card in cards {
        // The site shows this variant's 12000 power as its counter
        if region == "jp" && card.image_name == "OP17-062_p3" && card.power == "-" && card.counter == "12000" {
            card.power = "12000".to_string();
            card.counter = "-".to_string();
        }
    }
}

// Checks each image new to the saved cards once, and points the cards whose
// image is missing at the fallback host. Saved images keep the host they were
// saved with, so a normal run makes no requests here.
async fn use_fallback_images(
    client: &Client,
    cards: &mut [Card],
    saved_cards: &[Card],
    fallback_image_base: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let saved_images: HashSet<&str> = saved_cards.iter().map(|card| card.image_name.as_str()).collect();
    let mut checked = HashSet::new();
    let mut missing = HashSet::new();

    for card in cards.iter() {
        if saved_images.contains(card.image_name.as_str()) || !checked.insert(card.image_name.clone()) {
            continue;
        }
        if is_image_missing(client, &card.image_url).await? {
            println!("No image at {}, using {}", card.image_url, fallback_image_base);
            missing.insert(card.image_name.clone());
        }
    }

    apply_fallback_images(cards, saved_cards, &missing, fallback_image_base);
    Ok(())
}

fn apply_fallback_images(
    cards: &mut [Card],
    saved_cards: &[Card],
    missing: &HashSet<String>,
    fallback_image_base: &str,
) {
    let saved_with_fallback: HashSet<&str> = saved_cards
        .iter()
        .filter(|card| card.image_url.starts_with(fallback_image_base))
        .map(|card| card.image_name.as_str())
        .collect();

    for card in cards {
        if missing.contains(&card.image_name) || saved_with_fallback.contains(card.image_name.as_str()) {
            card.image_url = format!("{}{}.png", fallback_image_base, card.image_name);
        }
    }
}

// Only a 404 counts as missing. Any other failure stops the run, so an image
// isn't saved with the wrong host because of a passing error.
async fn is_image_missing(client: &Client, url: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let response = client.head(url).header("User-Agent", USER_AGENT).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(true);
    }
    response.error_for_status()?;
    Ok(false)
}

// When the site moves or renames the card set block, every card comes back
// without a set. Stop the run instead of saving that.
fn check_card_sets_found(cards: &[Card], region: &str) -> Result<(), Box<dyn std::error::Error>> {
    if cards.is_empty() {
        return Err(format!("No {} cards found; the card list page has probably changed", region).into());
    }

    let missing = cards.iter().filter(|card| card.card_sets.is_empty()).count();
    if missing * 20 > cards.len() {
        return Err(format!(
            "{} of {} {} cards have no card set; the card list page has probably changed",
            missing,
            cards.len(),
            region
        )
        .into());
    }

    Ok(())
}

fn parse_cards(html_content: &str, image_base: &str) -> Result<Vec<Card>, Box<dyn std::error::Error>> {
    let document = Html::parse_document(html_content);
    let modal_col_selector = Selector::parse("dl.modalCol").unwrap();

    document
        .select(&modal_col_selector)
        .map(|element| parse_single_card(&element, image_base))
        .collect()
}

fn parse_single_card(element: &ElementRef, base_image_url: &str) -> Result<Card, Box<dyn std::error::Error>> {
    let info_col_selector = Selector::parse(".infoCol > span").unwrap();
    let card_name_selector = Selector::parse(".cardName").unwrap();
    let front_col_selector = Selector::parse(".frontCol img").unwrap();
    let back_col_selector = Selector::parse(".backCol").unwrap();
    
    // Extract basic info
    let mut info_spans = element.select(&info_col_selector);
    let card_number = info_spans.next()
        .ok_or("Missing card number")?
        .text()
        .collect::<String>()
        .trim()
        .to_string();
        
    let rarity = parse_rarity(&info_spans.next()
        .ok_or("Missing rarity")?
        .text()
        .collect::<String>())?;
        
    let card_type = parse_card_type(&info_spans.next()
        .ok_or("Missing card type")?
        .text()
        .collect::<String>())?;
    
    // Extract card name
    let card_name = decode_html_entities(&element.select(&card_name_selector)
        .next()
        .ok_or("Missing card name")?
        .text()
        .collect::<String>()
        .replace(" (Parallel)", ""))
        .into_owned();
    
    // Extract image URL
    let image_src = element.select(&front_col_selector)
        .next()
        .ok_or("Missing image")?
        .value()
        .attr("data-src")
        .ok_or("Missing image src")?;
        
    let image_name = image_src.rsplit('/').next()
        .ok_or("Invalid image URL")?
        .to_string();
        
    let image_name = image_name.split('.').next()
        .ok_or("Invalid image name")?
        .to_string();

    let image_url = format!("{}{}.png", base_image_url, image_name);

    // Extract back col info
    let back_col = element.select(&back_col_selector)
        .next()
        .ok_or("Missing back column")?;
    
    let (life, cost) = parse_life_cost(&back_col)?;
    let attributes = parse_attributes(&back_col)?;
    let power = parse_power(&back_col)?;
    let counter = parse_counter(&back_col)?;
    let block_icon = parse_block_icon(&back_col)?;
    let colors = parse_colors(&back_col)?;
    let types = parse_types(&back_col)?;
    let (effects, card_effects) = parse_effects(&back_col)?;
    let card_sets = parse_card_sets(element)?;
    
    let is_alternate_art = image_url.contains(&format!("{}_", card_number)) && 
        !card_sets.contains("Included in");

    Ok(Card {
        card_name,
        card_number,
        rarity,
        is_alternate_art,
        card_type,
        image_url,
        life,
        cost,
        attributes,
        power,
        counter,
        block_icon,
        colors,
        types,
        effects: Some(effects),
        card_effects,
        card_sets,
        image_name,
    })
}

fn parse_life_cost(element: &ElementRef) -> Result<(String, String), Box<dyn std::error::Error>> {
    let cost_selector = Selector::parse(".cost").unwrap();
    if let Some(cost_element) = element.select(&cost_selector).next() {
        let content = cost_element.inner_html();
        if content.contains("Cost") {
            Ok(("-".to_string(), content.replace("<h3>Cost</h3>", "")))
        } else {
            Ok((content.replace("<h3>Life</h3>", ""), "-".to_string()))
        }
    } else {
        Ok(("-".to_string(), "-".to_string()))
    }
}

fn parse_attributes(element: &ElementRef) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let attribute_selector = Selector::parse(".attribute i").unwrap();
    let mut attributes = Vec::new();
    
    for attr in element.select(&attribute_selector) {
        let attr_text = decode_html_entities(&attr.text().collect::<String>()).into_owned();
        for part in attr_text.split('/') {
            attributes.push(part.trim().to_string());
        }
    }
    
    if attributes.is_empty() {
        attributes.push("-".to_string());
    }
    
    Ok(attributes)
}

fn parse_power(element: &ElementRef) -> Result<String, Box<dyn std::error::Error>> {
    let power_selector = Selector::parse(".power").unwrap();
    if let Some(power_element) = element.select(&power_selector).next() {
        Ok(power_element.inner_html().replace("<h3>Power</h3>", ""))
    } else {
        Ok("-".to_string())
    }
}

fn parse_counter(element: &ElementRef) -> Result<String, Box<dyn std::error::Error>> {
    let counter_selector = Selector::parse(".counter").unwrap();
    if let Some(counter_element) = element.select(&counter_selector).next() {
        Ok(counter_element.inner_html().replace("<h3>Counter</h3>", ""))
    } else {
        Ok("-".to_string())
    }
}

fn parse_colors(element: &ElementRef) -> Result<Vec<Color>, Box<dyn std::error::Error>> {
    let color_selector = Selector::parse(".color").unwrap();
    let mut colors = Vec::new();
    
    if let Some(color_element) = element.select(&color_selector).next() {
        let color_text = color_element.inner_html()
            .replace("<h3>Color</h3>", "");
            
        for color_str in color_text.split('/') {
            colors.push(match color_str.trim() {
                "Red" => Color::Red,
                "Blue" => Color::Blue,
                "Green" => Color::Green,
                "Yellow" => Color::Yellow,
                "Black" => Color::Black,
                "Purple" => Color::Purple,
                _ => return Err(format!("Unknown color: {}", color_str).into()),
            });
        }
    }
    
    Ok(colors)
}

fn parse_block_icon(element: &ElementRef) -> Result<String, Box<dyn std::error::Error>> {
    let block_selector = Selector::parse(".block").unwrap();
    
    if let Some(block_element) = element.select(&block_selector).next() {
        let block_text = block_element.inner_html();
        // Extract the number after the closing h3 tag
        if let Some(idx) = block_text.find("</h3>") {
            let number = block_text[idx + 5..].trim().to_string();
            return Ok(number);
        }
    }
    
    Ok("-".to_string()) // Return default value if no block icon is found
}

fn parse_types(element: &ElementRef) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let type_selector = Selector::parse(".feature").unwrap();
    let mut types = Vec::new();
    
    if let Some(type_element) = element.select(&type_selector).next() {
        let type_text = type_element.inner_html()
            .replace("<h3>Type</h3>", "");
            
        for type_str in type_text.split('/') {
            let parsed_type = decode_html_entities(type_str.trim()).into_owned();
            types.push(match parsed_type.as_str() {
                "Smile" => "SMILE".to_string(),
                _ => parsed_type,
            });
        }
    }
    
    Ok(types)
}

fn parse_effects(element: &ElementRef) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    let text_selector = Selector::parse(".text").unwrap();
    let trigger_selector = Selector::parse(".trigger").unwrap();
    
    let mut effects = String::new();
    let mut card_effects = Vec::new();
    
    if let Some(text_element) = element.select(&text_selector).next() {
        effects = text_element.inner_html().replace("<h3>Effect</h3>", "");
    }

    if let Some(trigger_element) = element.select(&trigger_selector).next() {
        effects.push(' ');
        effects.push_str(&trigger_element.inner_html().replace("<h3>Trigger</h3>", ""));
    }

    let effects = escape_attribute_tags(&effects);

    for keyword in EFFECT_KEYWORDS {
        if effects.contains(keyword) {
            card_effects.push(keyword.to_string());
        }
    }

    if card_effects.is_empty() {
        card_effects.push("-".to_string());
    }

    Ok((effects, card_effects))
}

// The site sometimes writes an attribute unescaped ("<Slash>"), which the HTML
// parser reads as an unclosed element. Write it escaped like the rest of the
// text ("&lt;Slash&gt;").
fn escape_attribute_tags(html: &str) -> String {
    let mut html = html.to_string();
    for attribute in ATTRIBUTES {
        let tag = attribute.to_lowercase();
        html = html
            .replace(&format!("<{}>", tag), &format!("&lt;{}&gt;", attribute))
            .replace(&format!("</{}>", tag), "");
    }
    html
}

// "[OP15-EB04]" -> "[OP-15-EB04]", for any set prefix
static SET_CODE_WITHOUT_DASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([A-Z]+)(\d)").unwrap());
// "-ROMANCE DAWN-[OP-01]" -> "-ROMANCE DAWN- [OP-01]"
static SET_CODE_WITHOUT_SPACE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-\[([A-Z])").unwrap());

// Takes the card's whole entry, not just .backCol: the site has moved this
// block out of .backCol and renamed its heading ("Card Set(s)" became
// "Information Obtained"), and added product links inside it. Only the
// block's own text is the set, so none of that matters.
fn parse_card_sets(element: &ElementRef) -> Result<String, Box<dyn std::error::Error>> {
    let set_selector = Selector::parse(".getInfo").unwrap();
    let mut card_sets = String::new();

    if let Some(set_element) = element.select(&set_selector).next() {
        card_sets = set_element
            .children()
            .filter_map(|child| child.value().as_text())
            .map(|text| text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ");

        // Handle special cases
        if card_sets == "OP-05" {
            card_sets = "[OP05] -AWAKENING OF THE NEW ERA- [OP05]".to_string();
        }
        
        card_sets = match card_sets.as_str() {
            "[OP-06] -Wings of Captain- [OP-06]" | "OP-06" => 
                "[OP-06] -WINGS OF THE CAPTAIN- [OP-06]".to_string(),
            "[OP-07] -500 Years in the Future- [OP-07]" | "OP-07" => 
                "[OP-07] -500 YEARS IN THE FUTURE- [OP-07]".to_string(),
            "[OP-08] -Two Legends- [OP-08]" | "OP-08" => 
                "[OP-08] -TWO LEGENDS- [OP-08]".to_string(),
            "[OP-09] -Emperors in the New World- [OP-09]" | "OP-09" => 
                "[OP-09] -EMPERORS IN THE NEW WORLD- [OP-09]".to_string(),
            "[EB-01] -Memorial Collection- [EB-01]" | "EB-01" => 
                "[EB-01] -MEMORIAL COLLECTION- [EB-01]".to_string(),
            _ => card_sets,
        };
        
        card_sets = SET_CODE_WITHOUT_DASH
            .replace_all(&card_sets, "[${1}-${2}")
            .into_owned();
        card_sets = SET_CODE_WITHOUT_SPACE
            .replace_all(&card_sets, "- [${1}")
            .into_owned();
    }

    // Text nodes are already entity-decoded
    Ok(card_sets)
}

fn parse_rarity(text: &str) -> Result<Rarity, Box<dyn std::error::Error>> {
    Ok(match text.trim() {
        "C" => Rarity::Common,
        "UC" => Rarity::Uncommon,
        "R" => Rarity::Rare,
        "SR" => Rarity::SuperRare,
        "L" => Rarity::Leader,
        "SP CARD" => Rarity::SpecialCard,
        "SEC" => Rarity::SecretRare,
        "P" => Rarity::Promo,
        "TR" => Rarity::TreasureRare,
        other => {
            eprintln!("Unknown rarity {:?}, saved as is", other);
            Rarity::Other(other.to_string())
        }
    })
}

fn parse_card_type(text: &str) -> Result<CardType, Box<dyn std::error::Error>> {
    Ok(match text.trim().to_uppercase().as_str() {
        "LEADER" => CardType::LEADER,
        "STAGE" => CardType::STAGE,
        "EVENT" => CardType::EVENT,
        "CHARACTER" => CardType::CHARACTER,
        other => {
            eprintln!("Unknown card type {:?}, saved as is", other);
            CardType::Other(other.to_string())
        }
    })
}

// Merges this run's cards into the saved ones.
//
// Every image the site lists replaces all saved entries for that image. A
// card whose set name the site rewords is updated in place rather than saved
// a second time, and duplicates left by an earlier run are cleared. An image
// can legitimately be listed under two products, so a run keeps one entry per
// image and set. Saved cards the site no longer lists are kept.
fn merge_cards(saved_cards: Vec<Card>, live_cards: Vec<Card>) -> Vec<Card> {
    let mut live_by_image: HashMap<String, Vec<Card>> = HashMap::new();
    let mut image_order = Vec::new();

    for card in live_cards {
        let group = live_by_image.entry(card.image_name.clone()).or_insert_with(|| {
            image_order.push(card.image_name.clone());
            Vec::new()
        });
        // Multicolour cards are listed on the page for each of their colours
        match group.iter_mut().find(|listed| listed.card_sets == card.card_sets) {
            Some(listed) => *listed = card,
            None => group.push(card),
        }
    }

    let mut cards = Vec::new();

    // Update cards in their saved position, so cards that sort equally keep
    // their order
    for card in saved_cards {
        let Some(group) = live_by_image.get_mut(&card.image_name) else {
            // The site no longer lists this image
            cards.push(card);
            continue;
        };
        // A saved entry the site no longer lists under this set is dropped
        if let Some(index) = group.iter().position(|listed| listed.card_sets == card.card_sets) {
            cards.push(group.remove(index));
        }
    }

    // New images and sets, in the order the site lists them
    for image_name in image_order {
        cards.extend(live_by_image.remove(&image_name).unwrap_or_default());
    }

    cards.sort();
    cards
}

fn save_output(output_dir: &str, cards: Vec<Card>) -> Result<(), Box<dyn std::error::Error>> {
    // Create output directory if it doesn't exist
    fs::create_dir_all(output_dir)?;

    // Save full cards data
    fs::write(
        format!("{}/cards.json", output_dir),
        serde_json::to_string_pretty(&cards)?,
    )?;

    // // Save cards without effects
    // let cards_without_effects: Vec<_> = existing_cards.iter()
    //     .map(|card| {
    //         let mut card = card.clone();
    //         card.effects = None;
    //         card
    //     })
    //     .collect();

    // fs::write(
    //     format!("{}/cards-no-effect.json", output_dir),
    //     serde_json::to_string_pretty(&cards_without_effects)?,
    // )?;

    // Generate and save filters
    let filters = generate_filters(&cards);
    fs::write(
        format!("{}/filters.json", output_dir),
        serde_json::to_string_pretty(&filters)?,
    )?;

    Ok(())
}

fn load_existing_cards_from_output(output_dir: &str) -> Result<Vec<Card>, Box<dyn std::error::Error>> {
    let path = format!("{}/cards.json", output_dir);
    if let Ok(content) = fs::read_to_string(&path) {
        Ok(serde_json::from_str(&content)?)
    } else {
        Ok(Vec::new())
    }
}

fn generate_filters(cards: &[Card]) -> serde_json::Value {
    let mut filters = serde_json::Map::new();
    
    // Collect unique values for each field
    let card_names: HashSet<_> = cards.iter().map(|c| &c.card_name).collect();
    let card_numbers: HashSet<_> = cards.iter().map(|c| &c.card_number).collect();
    let rarities: HashSet<_> = cards.iter().map(|c| &c.rarity).collect();
    let card_types: HashSet<_> = cards.iter().map(|c| &c.card_type).collect();
    let life_values: HashSet<_> = cards.iter().map(|c| &c.life).collect();
    let cost_values: HashSet<_> = cards.iter().map(|c| &c.cost).collect();
    let powers: HashSet<_> = cards.iter().map(|c| &c.power).collect();
    let counters: HashSet<_> = cards.iter().map(|c| &c.counter).collect();
    let block_icons: HashSet<_> = cards.iter().map(|c| &c.block_icon).collect();
    let card_sets: HashSet<_> = cards.iter().map(|c| &c.card_sets).collect();
    
    // Collect all unique attributes and types across all cards
    let mut attributes = HashSet::new();
    let mut types = HashSet::new();
    let mut card_effects = HashSet::new();
    
    for card in cards {
        attributes.extend(card.attributes.iter().cloned());
        types.extend(card.types.iter().cloned());
        card_effects.extend(card.card_effects.iter().cloned());
    }
    
    // Add all collected values to filters, sorted alphabetically
    filters.insert("card_names".to_string(), json!(sorted_vec(card_names)));
    filters.insert("card_numbers".to_string(), json!(sorted_vec(card_numbers)));
    filters.insert("rarities".to_string(), json!(sorted_vec(rarities)));
    filters.insert("card_types".to_string(), json!(sorted_vec(card_types)));
    filters.insert("life_values".to_string(), json!(sorted_vec(life_values)));
    filters.insert("cost_values".to_string(), json!(sorted_vec(cost_values)));
    filters.insert("powers".to_string(), json!(sorted_vec(powers)));
    filters.insert("counters".to_string(), json!(sorted_vec(counters)));
    filters.insert("block_icons".to_string(), json!(sorted_vec(block_icons)));
    filters.insert("attributes".to_string(), json!(sorted_vec(attributes)));
    filters.insert("types".to_string(), json!(sorted_vec(types)));
    filters.insert("card_effects".to_string(), json!(sorted_vec(card_effects)));
    filters.insert("card_sets".to_string(), json!(sorted_vec(card_sets)));
    
    serde_json::Value::Object(filters)
}

fn sorted_vec<T: Ord>(set: HashSet<T>) -> Vec<T> {
    let mut vec: Vec<T> = set.into_iter().collect();
    vec.sort();
    vec
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(image_name: &str, card_sets: &str) -> Card {
        Card {
            card_name: "Test".to_string(),
            card_number: image_name.split('_').next().unwrap().to_string(),
            rarity: Rarity::Common,
            is_alternate_art: image_name.contains('_'),
            card_type: CardType::CHARACTER,
            image_url: String::new(),
            life: "-".to_string(),
            cost: "1".to_string(),
            attributes: vec![],
            power: "1000".to_string(),
            counter: "-".to_string(),
            block_icon: "1".to_string(),
            colors: vec![Color::Red],
            types: vec![],
            effects: None,
            card_effects: vec![],
            card_sets: card_sets.to_string(),
            image_name: image_name.to_string(),
        }
    }

    fn sets_from(html: &str) -> String {
        let document = Html::parse_document(html);
        let selector = Selector::parse("dl.modalCol").unwrap();
        let element = document.select(&selector).next().unwrap();
        parse_card_sets(&element).unwrap()
    }

    fn keys(cards: &[Card]) -> Vec<(&str, &str)> {
        cards.iter().map(|c| (c.image_name.as_str(), c.card_sets.as_str())).collect()
    }

    #[test]
    fn reads_card_sets_inside_back_col() {
        let html = r#"<dl class="modalCol"><dd><div class="backCol">
            <div class="getInfo"><h3>Card Set(s)</h3>-ROMANCE DAWN- [OP01]</div>
        </div></dd></dl>"#;
        assert_eq!(sets_from(html), "-ROMANCE DAWN- [OP-01]");
    }

    #[test]
    fn reads_card_sets_after_back_col_with_product_links() {
        let html = r#"<dl class="modalCol"><dd><div class="backCol"></div>
            <div class="getInfo"><h3>Information Obtained</h3>-Zoro &amp; Sanji- [ST-12]
                <div class="getInfoBtnCol"><a href="./?series=1">CARDS</a></div>
            </div></dd></dl>"#;
        assert_eq!(sets_from(html), "-Zoro & Sanji- [ST-12]");
    }

    #[test]
    fn normalizes_set_codes_for_any_prefix() {
        let html = |sets: &str| format!(
            r#"<dl class="modalCol"><div class="getInfo"><h3>x</h3>{}</div></dl>"#,
            sets
        );
        assert_eq!(sets_from(&html("-KAMI- [OP15-EB04]")), "-KAMI- [OP-15-EB04]");
        assert_eq!(sets_from(&html("-NEW-[PEB01]")), "-NEW- [PEB-01]");
        assert_eq!(sets_from(&html("-NEW- [PEB-01]")), "-NEW- [PEB-01]");
        assert_eq!(sets_from(&html("Promotion Pack 2026")), "Promotion Pack 2026");
    }

    #[test]
    fn sorts_sets_of_any_prefix_by_code() {
        let info = extract_set_info("-KAMI- [OP-15-EB04]");
        assert_eq!((info.set_type.as_str(), info.set_number), ("OP", 15));
        let info = extract_set_info("-NEW- [PEB-01]");
        assert_eq!((info.set_type.as_str(), info.set_number), ("PEB", 1));

        let mut cards = vec![
            card("SD01-001", "Set Sail Deck Set [SD-01]"),
            card("PEB01-001", "-NEW- [PEB-01]"),
            card("GC01-001", "GIFT COLLECTION 2023 [GC-01]"),
            card("OP15-001", "-KAMI- [OP-15-EB04]"),
            card("OP01-001", "-ROMANCE DAWN- [OP-01]"),
            card("GC01-002", "GIFT COLLECTION 2023 [GC-01]"),
        ];
        cards.sort();
        let order: Vec<&str> = cards.iter().map(|c| c.image_name.as_str()).collect();
        assert_eq!(
            order,
            ["OP01-001", "OP15-001", "PEB01-001", "GC01-001", "GC01-002", "SD01-001"]
        );
    }

    #[test]
    fn merge_replaces_cards_saved_without_a_set() {
        let saved = vec![
            card("OP01-001", "-ROMANCE DAWN- [OP-01]"),
            card("OP01-002", "-ROMANCE DAWN- [OP-01]"),
            card("OP01-001", ""),
            card("OP01-002", ""),
        ];
        let live = vec![
            card("OP01-001", "-ROMANCE DAWN- [OP-01]"),
            card("OP01-002", "-ROMANCE DAWN- [OP-01]"),
        ];
        assert_eq!(
            keys(&merge_cards(saved, live)),
            [("OP01-001", "-ROMANCE DAWN- [OP-01]"), ("OP01-002", "-ROMANCE DAWN- [OP-01]")]
        );
    }

    #[test]
    fn merge_follows_the_sites_set_listing_for_each_image() {
        let saved = vec![
            card("OP09-078_r1", "-PURPLE/BLACK Monkey.D.Luffy- [ST-26]"),
            card("OP09-078_r1", "-ONE PIECE CARD THE BEST vol.2- [PRB-02]"),
            card("OP02-001", "-PARAMOUNT WAR- [OP-02]"),
        ];
        let live = vec![
            // Listed on two colour pages
            card("OP09-078_r1", "-ONE PIECE CARD THE BEST vol.2- [PRB-02]"),
            card("OP09-078_r1", "-ONE PIECE CARD THE BEST vol.2- [PRB-02]"),
            // Listed under two products
            card("P-029_r1", "-Green Uta- [ST-16]"),
            card("P-029_r1", "-ONE PIECE CARD THE BEST- [PRB-01]"),
        ];
        assert_eq!(
            keys(&merge_cards(saved, live)),
            [
                // Not on the site any more: kept
                ("OP02-001", "-PARAMOUNT WAR- [OP-02]"),
                ("P-029_r1", "-Green Uta- [ST-16]"),
                ("P-029_r1", "-ONE PIECE CARD THE BEST- [PRB-01]"),
                ("OP09-078_r1", "-ONE PIECE CARD THE BEST vol.2- [PRB-02]"),
            ]
        );
    }

    #[test]
    fn refuses_a_card_list_where_most_cards_have_no_set() {
        let mut cards: Vec<Card> = (1..=20).map(|n| card(&format!("OP01-{:03}", n), "")).collect();
        assert!(check_card_sets_found(&cards, "en").is_err());

        for card in cards.iter_mut().skip(1) {
            card.card_sets = "-ROMANCE DAWN- [OP-01]".to_string();
        }
        assert!(check_card_sets_found(&cards, "en").is_ok());
        assert!(check_card_sets_found(&[], "en").is_err());
    }

    #[test]
    fn reads_effects_with_every_keyword_and_one_attribute_markup() {
        let html = r#"<dl class="modalCol"><div class="backCol">
            <div class="text"><h3>Effect</h3>[Rush: Character] Up to 1 of your <Slash> attribute Characters.<br>[Unblockable]</div>
            <div class="trigger"><h3>Trigger</h3>[DON!! x3] &lt;Wisdom&gt; cards</div>
        </div></dl>"#;
        let document = Html::parse_document(html);
        let selector = Selector::parse("dl.modalCol").unwrap();
        let element = document.select(&selector).next().unwrap();
        let (effects, card_effects) = parse_effects(&element).unwrap();

        assert_eq!(
            effects,
            "[Rush: Character] Up to 1 of your &lt;Slash&gt; attribute Characters.<br>[Unblockable] [DON!! x3] &lt;Wisdom&gt; cards"
        );
        assert_eq!(card_effects, ["[DON!! x3]", "[Rush: Character]", "[Unblockable]"]);
    }

    #[test]
    fn uses_the_fallback_image_host_for_missing_and_saved_fallback_images() {
        let jp = "https://onepiece-cardgame.com/images/cardlist/card/";
        let asia = "https://asia-en.onepiece-cardgame.com/images/cardlist/card/";
        let with_url = |image_name: &str, base: &str| {
            let mut card = card(image_name, "-ROMANCE DAWN- [OP-01]");
            card.image_url = format!("{}{}.png", base, image_name);
            card
        };

        let saved = vec![with_url("OP01-001", jp), with_url("OP01-057_p1", asia)];
        let mut live = vec![
            with_url("OP01-001", jp),
            with_url("OP01-057_p1", jp),
            with_url("OP12-063_p2", jp),
            with_url("OP12-001", jp),
        ];
        let missing = HashSet::from(["OP12-063_p2".to_string()]);
        apply_fallback_images(&mut live, &saved, &missing, asia);

        let urls: Vec<&str> = live.iter().map(|c| c.image_url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://onepiece-cardgame.com/images/cardlist/card/OP01-001.png",
                "https://asia-en.onepiece-cardgame.com/images/cardlist/card/OP01-057_p1.png",
                "https://asia-en.onepiece-cardgame.com/images/cardlist/card/OP12-063_p2.png",
                "https://onepiece-cardgame.com/images/cardlist/card/OP12-001.png",
            ]
        );
    }

    #[test]
    fn fixes_the_site_errors_only_where_the_site_is_still_wrong() {
        let with_stats = |image_name: &str, power: &str, counter: &str| {
            let mut card = card(image_name, "BOOSTER PACK -The World's Strongest Warriors- [OP-17]");
            card.power = power.to_string();
            card.counter = counter.to_string();
            card
        };
        let stats = |cards: &[Card]| -> Vec<(String, String)> {
            cards.iter().map(|c| (c.power.clone(), c.counter.clone())).collect()
        };

        let mut cards = vec![with_stats("OP17-062_p3", "-", "12000"), with_stats("OP17-062_p2", "-", "12000")];
        fix_site_errors(&mut cards, "jp");
        assert_eq!(
            stats(&cards),
            [("12000".to_string(), "-".to_string()), ("-".to_string(), "12000".to_string())]
        );

        // Once the site changes the card, its values are left alone
        let mut cards = vec![with_stats("OP17-062_p3", "13000", "-")];
        fix_site_errors(&mut cards, "jp");
        assert_eq!(stats(&cards), [("13000".to_string(), "-".to_string())]);

        let mut cards = vec![with_stats("OP17-062_p3", "-", "12000")];
        fix_site_errors(&mut cards, "en");
        assert_eq!(stats(&cards), [("-".to_string(), "12000".to_string())]);
    }

    #[test]
    fn keeps_unknown_rarities_and_types_as_written() {
        assert_eq!(parse_rarity("SP").unwrap(), Rarity::Other("SP".to_string()));
        assert_eq!(parse_card_type("Don").unwrap(), CardType::Other("DON".to_string()));
        assert_eq!(serde_json::to_string(&Rarity::Other("SP".to_string())).unwrap(), "\"SP\"");
        assert_eq!(serde_json::from_str::<Rarity>("\"SEC\"").unwrap(), Rarity::SecretRare);
        assert_eq!(serde_json::from_str::<Rarity>("\"SP\"").unwrap(), Rarity::Other("SP".to_string()));
    }
}
