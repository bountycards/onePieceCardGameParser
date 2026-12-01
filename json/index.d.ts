export interface Card {
    card_name: string;
    card_number: string;
    /** "C", "UC", "R", "SR", "L", "SP CARD", "SEC", "P", "TR", or a newer rarity as the site writes it */
    rarity: string;
    is_alternate_art: boolean;
    /** "LEADER", "STAGE", "EVENT", "CHARACTER", or a newer type as the site writes it */
    card_type: string;
    image_url: string;
    /** "-" when the card has no life */
    life: string;
    /** "-" when the card has no cost */
    cost: string;
    attributes: string[];
    power: string;
    counter: string;
    block_icon: string;
    colors: string[];
    types: string[];
    /** HTML: lines are separated by <br> */
    effects: string;
    /** Keywords found in the effect text, or ["-"] when there are none */
    card_effects: string[];
    card_sets: string;
    image_name: string;
}

/** Every value used across a region's cards, sorted */
export interface Filters {
    card_names: string[];
    card_numbers: string[];
    rarities: string[];
    card_types: string[];
    life_values: string[];
    cost_values: string[];
    powers: string[];
    counters: string[];
    block_icons: string[];
    attributes: string[];
    types: string[];
    card_effects: string[];
    card_sets: string[];
}

export interface Region {
    cards: Card[];
    filters: Filters;
}

/** The English cards, same as en.cards */
export declare const all: Card[];
export declare const en: Region;
export declare const jp: Region;
