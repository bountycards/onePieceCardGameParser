const enCards = require("./en/cards.json");
const enFilters = require("./en/filters.json");
const jpCards = require("./jp/cards.json");
const jpFilters = require("./jp/filters.json");

const en = { cards: enCards, filters: enFilters };
const jp = { cards: jpCards, filters: jpFilters };

// Plain names and identifiers only, so Node can find each export when the
// package is imported from an ES module: import { en } from "..."
module.exports = { all: enCards, en, jp };
