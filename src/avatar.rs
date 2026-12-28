//! Drawn profile pictures, put together from a fixed set of parts.
//!
//! Everything is drawn on 200 × 200; the head spans x 58–142 and y 46–140. The art
//! uses `currentColor` for the colour that belongs to the part. It has no ids, so
//! that many pictures fit on one page.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub struct Part {
    pub name: &'static str,
    pub label: &'static str,
    /// What a new picture starts with.
    default: &'static str,
    choices: &'static [Choice],
}

struct Choice {
    value: &'static str,
    label: &'static str,
    /// SVG, or the hex code of a colour.
    art: &'static str,
    /// What lies behind the head.
    back: &'static str,
    /// The [`season`](crate::views::layout::season) in which it can be picked; always if `None`.
    season: Option<&'static str>,
}

const fn choice(value: &'static str, label: &'static str, art: &'static str) -> Choice {
    layered(value, label, art, "")
}

const fn layered(
    value: &'static str,
    label: &'static str,
    art: &'static str,
    back: &'static str,
) -> Choice {
    Choice {
        value,
        label,
        art,
        back,
        season: None,
    }
}

const fn seasonal(season: &'static str, choice: Choice) -> Choice {
    Choice {
        season: Some(season),
        ..choice
    }
}

const PARTS: &[Part] = &[
    Part {
        name: "skin",
        label: "Hautfarbe",
        default: "light",
        choices: &[
            choice("pale", "sehr hell", "#fbdfcb"),
            choice("light", "hell", "#f2c6a0"),
            choice("tan", "gebräunt", "#dfa574"),
            choice("olive", "oliv", "#c68a56"),
            choice("brown", "braun", "#9c6239"),
            choice("dark", "dunkelbraun", "#80502f"),
            choice("deep", "sehr dunkel", "#663d28"),
        ],
    },
    Part {
        name: "face",
        label: "Gesicht",
        default: "smile",
        choices: &[
            choice(
                "smile",
                "lächelnd",
                r##"<g fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round"><path d="M76 82q7-5 14 0M110 82q7-5 14 0M88 115q12 10 24 0"/></g><g fill="#1c1412"><circle cx="83" cy="94" r="4"/><circle cx="117" cy="94" r="4"/></g>"##,
            ),
            choice(
                "laugh",
                "lachend",
                r##"<g fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round"><path d="M76 81q7-5 14 0M110 81q7-5 14 0M77 96q6-8 12 0M111 96q6-8 12 0"/></g><path fill="#5a1f1f" d="M87 112h26c0 9-6 13-13 13s-13-4-13-13z"/><path fill="#fff" d="M89 112h22v4H89z"/>"##,
            ),
            choice(
                "neutral",
                "gelassen",
                r##"<g fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round"><path d="M76 83h14M110 83h14M91 118h18"/></g><g fill="#1c1412"><circle cx="83" cy="94" r="4"/><circle cx="117" cy="94" r="4"/></g>"##,
            ),
            choice(
                "wink",
                "zwinkernd",
                r##"<g fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round"><path d="M76 81q7-5 14 0M110 84q7-4 14 0M111 95q6 4 12 0M89 116q12 9 23-3"/></g><circle fill="#1c1412" cx="83" cy="94" r="4"/>"##,
            ),
            choice(
                "lashes",
                "mit Wimpern",
                r##"<g fill="none" stroke="#1c1412" stroke-width="2.5" stroke-linecap="round"><path d="M76 81q7-5 14 0M110 81q7-5 14 0M81 91l-6-4M79 94l-6-1M119 91l6-4M121 94l6-1"/></g><g fill="#1c1412"><circle cx="83" cy="94" r="4"/><circle cx="117" cy="94" r="4"/></g><path fill="#b8433f" d="M88 115q6-4 12-1 6-3 12 1-12 11-24 0z"/>"##,
            ),
            choice(
                "tongue",
                "Zunge heraus",
                r##"<g fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round"><path d="M76 81q7-5 14 0M110 81q7-5 14 0M77 92l10 3-10 3M123 92l-10 3 10 3"/></g><path fill="#e0716e" d="M94 116h13v6a6.5 6.5 0 0 1-13 0z"/><path fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round" d="M88 115q12 3 24 0"/>"##,
            ),
            choice(
                "surprised",
                "überrascht",
                r##"<g fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round"><path d="M76 78q7-6 14 0M110 78q7-6 14 0"/></g><g fill="#fff"><circle cx="83" cy="94" r="7"/><circle cx="117" cy="94" r="7"/></g><g fill="#1c1412"><circle cx="83" cy="94" r="3.5"/><circle cx="117" cy="94" r="3.5"/></g><ellipse fill="#5a1f1f" cx="100" cy="118" rx="5.5" ry="7"/>"##,
            ),
            choice(
                "sceptical",
                "skeptisch",
                r##"<g fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round"><path d="M76 85l14 1M110 80q7-6 14-1M90 119q9-5 19-2"/></g><g fill="#1c1412"><circle cx="85" cy="95" r="4"/><circle cx="119" cy="95" r="4"/></g>"##,
            ),
            choice(
                "tired",
                "müde",
                r##"<g fill="none" stroke="#1c1412" stroke-width="3" stroke-linecap="round"><path d="M76 84q7-3 14 0M110 84q7-3 14 0M76 94h14M110 94h14M92 119q8-4 16 0"/></g><path fill="#1c1412" d="M79 94h8a4 4 0 0 1-8 0zM113 94h8a4 4 0 0 1-8 0z"/>"##,
            ),
        ],
    },
    Part {
        name: "hair",
        label: "Haare",
        default: "short",
        choices: &[
            choice("none", "keine", ""),
            choice(
                "buzz",
                "sehr kurz",
                r##"<path fill-opacity=".65" d="M57 88C54 58 74 43 100 43s46 15 43 45c-3-9-6-14-11-18-20-5-44-5-64 0-5 4-8 9-11 18z"/>"##,
            ),
            choice(
                "short",
                "kurz",
                r##"<path d="M57 92C50 56 70 34 100 34s50 22 43 58c-4-3-5-11-7-18-10-3-20-5-36-5s-26 2-36 5c-2 7-3 15-7 18z"/>"##,
            ),
            choice(
                "side",
                "Seitenscheitel",
                r##"<path d="M57 92C47 54 72 32 106 33c32 1 46 25 37 59-4-3-6-12-8-20-22 2-42-4-52-15-4 9-12 15-19 17-2 7-3 15-7 18z"/>"##,
            ),
            choice(
                "spiky",
                "stachelig",
                r##"<path d="M57 91 49 64l12 1-5-23 17 8 5-21 14 14 12-18 9 18 16-11v21l17-5-6 19 11 3-8 21c-3-6-5-12-7-18l-13 3-12-7-11 7-11-7-12 7-13-4c-2 7-3 13-7 19z"/>"##,
            ),
            choice(
                "curly",
                "Locken",
                r##"<circle cx="60" cy="78" r="11"/><circle cx="65" cy="60" r="14"/><circle cx="80" cy="47" r="15"/><circle cx="100" cy="42" r="16"/><circle cx="120" cy="47" r="15"/><circle cx="135" cy="60" r="14"/><circle cx="140" cy="78" r="11"/><circle cx="82" cy="62" r="11"/><circle cx="100" cy="60" r="12"/><circle cx="118" cy="62" r="11"/>"##,
            ),
            layered(
                "afro",
                "Afro",
                r##"<path d="M57 92C50 56 70 40 100 40s50 16 43 52c-3-8-6-14-11-19-20-6-44-6-64 0-5 5-8 11-11 19z"/>"##,
                r##"<circle cx="100" cy="72" r="57"/>"##,
            ),
            layered(
                "bob",
                "Bob",
                r##"<path d="M57 94C49 54 72 32 100 32s51 22 43 62c-3-7-5-13-6-19-24 4-50 4-74 0-1 6-3 12-6 19z"/>"##,
                r##"<path d="M49 84C46 46 72 30 100 30s54 16 51 54l5 47c-12 8-26 8-34 5H78c-8 3-22 3-34-5z"/>"##,
            ),
            layered(
                "long",
                "lang",
                r##"<path d="M56 102C46 54 72 32 100 32s54 22 44 70c-3-15-7-26-15-32-12-5-22-12-27-24-6 12-18 19-31 24-8 6-12 17-15 32z"/>"##,
                r##"<path d="M49 86C44 44 72 30 100 30s56 14 51 56c0 32 6 62 14 88H35c8-26 14-56 14-88z"/>"##,
            ),
            layered(
                "ponytail",
                "Pferdeschwanz",
                r##"<path d="M57 90C51 54 72 35 100 35s49 19 43 55c-4-13-12-23-20-26-14-4-32-4-46 0-8 3-16 13-20 26z"/>"##,
                r##"<path d="M126 42c34-12 52 18 44 52-4 18-2 30 5 40-24 4-38-12-35-36 2-20 0-40-14-56z"/>"##,
            ),
            layered(
                "bun",
                "Dutt",
                r##"<path d="M57 90C51 54 72 35 100 35s49 19 43 55c-4-13-12-23-20-26-14-4-32-4-46 0-8 3-16 13-20 26z"/>"##,
                r##"<circle cx="100" cy="28" r="17"/>"##,
            ),
            choice(
                "braids",
                "Zöpfe",
                r##"<path d="M56 100C46 54 72 34 100 34s54 20 44 66c-3-14-7-24-15-30-12-5-23-12-29-24-6 12-17 19-29 24-8 6-12 16-15 30z"/><ellipse cx="54" cy="108" rx="9" ry="11"/><ellipse cx="51" cy="125" rx="9" ry="11"/><ellipse cx="49" cy="142" rx="9" ry="11"/><ellipse cx="48" cy="164" rx="7" ry="10"/><ellipse cx="146" cy="108" rx="9" ry="11"/><ellipse cx="149" cy="125" rx="9" ry="11"/><ellipse cx="151" cy="142" rx="9" ry="11"/><ellipse cx="152" cy="164" rx="7" ry="10"/><path stroke="#fff" stroke-width="4" d="M42 153h14M144 153h14"/>"##,
            ),
        ],
    },
    Part {
        name: "hair_color",
        label: "Haar- und Bartfarbe",
        default: "brown",
        choices: &[
            choice("black", "schwarz", "#241d1c"),
            choice("dark", "dunkelbraun", "#472e22"),
            choice("brown", "braun", "#75492c"),
            choice("ginger", "rot", "#b8562a"),
            choice("blond", "blond", "#dcae5c"),
            choice("grey", "grau", "#9b9b9b"),
            choice("blue", "blau", "#3f6fc4"),
            choice("pink", "rosa", "#db6ea3"),
            choice("green", "grün", "#3f9b6e"),
        ],
    },
    Part {
        name: "beard",
        label: "Bart",
        default: "none",
        choices: &[
            choice("none", "keiner", ""),
            choice(
                "stubble",
                "Stoppeln",
                r##"<path fill-opacity=".3" fill-rule="evenodd" d="M58 90c2 36 18 50 42 50s40-14 42-50c-4 10-8 14-14 16-8-4-18-3-28-3s-20-1-28 3c-6-2-10-6-14-16zm28 27a14 8 0 1 0 28 0 14 8 0 1 0-28 0z"/>"##,
            ),
            choice(
                "moustache",
                "Schnurrbart",
                r##"<path d="M100 107c-6-4-17-3-23 5 8 3 18 2 23-2 5 4 15 5 23 2-6-8-17-9-23-5z"/>"##,
            ),
            choice(
                "goatee",
                "Kinnbart",
                r##"<path d="M87 127c5 3 21 3 26 0 1 12-4 22-13 22s-14-10-13-22z"/>"##,
            ),
            choice(
                "circle",
                "rund um den Mund",
                r##"<path fill-rule="evenodd" d="M100 105c-14-3-22 3-22 14 0 16 8 29 22 29s22-13 22-29c0-11-8-17-22-14zm-15 12a15 9 0 1 0 30 0 15 9 0 1 0-30 0z"/>"##,
            ),
            choice(
                "full",
                "Vollbart",
                r##"<path fill-rule="evenodd" d="M57 86c0 46 18 66 43 66s43-20 43-66c-4 12-8 18-15 21-8-5-18-4-28-4s-20-1-28 4c-7-3-11-9-15-21zm28 31a15 9 0 1 0 30 0 15 9 0 1 0-30 0z"/>"##,
            ),
        ],
    },
    Part {
        name: "glasses",
        label: "Brille",
        default: "none",
        choices: &[
            choice("none", "keine", ""),
            choice(
                "round",
                "rund",
                r##"<g fill="#fff" fill-opacity=".25" stroke="#26221f" stroke-width="3"><circle cx="82" cy="94" r="13"/><circle cx="118" cy="94" r="13"/><path fill="none" d="M95 92q5-4 10 0M69 92l-10-3M131 92l10-3"/></g>"##,
            ),
            choice(
                "square",
                "eckig",
                r##"<g fill="#fff" fill-opacity=".25" stroke="#26221f" stroke-width="3.5"><rect x="68" y="84" width="27" height="20" rx="4"/><rect x="105" y="84" width="27" height="20" rx="4"/><path fill="none" d="M95 91q5-3 10 0M68 90l-9-2M132 90l9-2"/></g>"##,
            ),
            choice(
                "cat",
                "Katzenaugen",
                r##"<g fill="#fff" fill-opacity=".25" stroke="#8f2f45" stroke-width="3.5" stroke-linejoin="round"><path d="M95 89c0 11-5 16-13 16s-14-6-17-22c9 2 20 2 30 6zM105 89c0 11 5 16 13 16s14-6 17-22c-9 2-20 2-30 6z"/><path fill="none" d="M95 91q5-3 10 0"/></g>"##,
            ),
            choice(
                "half",
                "Halbrand",
                r##"<g fill="none" stroke="#26221f"><path stroke-width="1.5" stroke-opacity=".6" d="M69 88c0 24 26 24 26 0M105 88c0 24 26 24 26 0"/><path stroke-width="4.5" stroke-linecap="round" d="M68 87h27M105 87h27"/><path stroke-width="3" d="M95 89q5-3 10 0M68 87l-9 1M132 87l9 1"/></g>"##,
            ),
            choice(
                "sun",
                "Sonnenbrille",
                r##"<path fill="none" stroke="#1d1b1a" stroke-width="3.5" d="M94 88h12M68 88l-9-1M132 88l9-1"/><path fill="#1d1b1a" d="M66 85h30c0 14-5 21-15 21s-15-9-15-21zM104 85h30c0 12-5 21-15 21s-15-7-15-21z"/><path stroke="#fff" stroke-opacity=".35" stroke-width="3" stroke-linecap="round" d="M74 98l8-9M112 98l8-9"/>"##,
            ),
        ],
    },
    Part {
        name: "headwear",
        label: "Kopfbedeckung",
        default: "none",
        choices: &[
            choice("none", "keine", ""),
            choice(
                "cap",
                "Kappe",
                r##"<path d="M54 74C50 42 74 27 100 27s50 15 46 47c-28-8-64-8-92 0z"/><circle cx="100" cy="27" r="4"/><path d="M52 75c10-17 86-17 96 0 5 3 7 7 5 9-30-10-76-10-106 0-2-2 0-6 5-9z"/><path fill="#000" fill-opacity=".22" d="M52 75c10-17 86-17 96 0 5 3 7 7 5 9-30-10-76-10-106 0-2-2 0-6 5-9z"/>"##,
            ),
            choice(
                "beanie",
                "Haube",
                r##"<circle cx="100" cy="21" r="11"/><path d="M54 70C50 38 74 25 100 25s50 13 46 45z"/><rect x="50" y="60" width="100" height="18" rx="8"/><rect fill="#fff" fill-opacity=".3" x="50" y="60" width="100" height="18" rx="8"/>"##,
            ),
            choice(
                "hat",
                "Hut",
                r##"<path d="M63 68c-1-26 6-42 20-42 7 0 10 5 17 5s10-5 17-5c14 0 21 16 20 42z"/><path fill="#000" fill-opacity=".35" d="M63 56h74v12H63z"/><ellipse cx="100" cy="70" rx="64" ry="9"/>"##,
            ),
            choice(
                "headband",
                "Stirnband",
                r##"<path d="M57 82c1-7 2-12 4-17 24-8 54-8 78 0 2 5 3 10 4 17-26-8-60-8-86 0z"/>"##,
            ),
            choice(
                "headphones",
                "Kopfhörer",
                r##"<path fill="none" stroke="currentColor" stroke-width="8" d="M54 92C46 12 154 12 146 92"/><rect x="43" y="80" width="18" height="32" rx="8"/><rect x="139" y="80" width="18" height="32" rx="8"/><path fill="#000" fill-opacity=".25" d="M55 82h6v28h-6zM139 82h6v28h-6z"/>"##,
            ),
            choice(
                "hijab",
                "Kopftuch",
                r##"<path fill-rule="evenodd" d="M100 28C60 28 46 56 48 92c1 30-6 50-18 68 26 34 114 34 140 0-12-18-19-38-18-68 2-36-12-64-52-64zM65 92c0 28 15 46 35 46s35-18 35-46c0-24-13-36-35-36S65 68 65 92z"/><path fill="none" stroke="#000" stroke-opacity=".2" stroke-width="3" stroke-linecap="round" d="M62 120c14 30 46 38 82 30M56 138c12 20 34 30 60 30"/>"##,
            ),
            choice(
                "turban",
                "Turban",
                r##"<path d="M53 78C40 40 68 18 100 18s60 22 47 60c-12-10-28-18-47-24-19 6-35 14-47 24z"/><path fill="none" stroke="#000" stroke-opacity=".22" stroke-width="3" stroke-linecap="round" d="M100 54C84 44 68 42 53 50M100 54c16-10 32-12 47-4M100 54C90 38 78 32 66 34M100 54c10-16 22-22 34-20M100 54V20"/>"##,
            ),
            choice(
                "graduate",
                "Maturahut",
                r##"<path d="M62 46h76v28c-22-8-54-8-76 0z"/><path fill="#000" fill-opacity=".25" d="M62 46h76v28c-22-8-54-8-76 0z"/><path d="M100 16l74 25-74 25-74-25z"/><path fill="none" stroke="#e5b93c" stroke-width="3" d="M100 41l54 10v24"/><path fill="#e5b93c" d="M150 72h8l2 18h-12z"/>"##,
            ),
            choice(
                "crown",
                "Krone",
                r##"<path d="M62 64l-8-38 25 17 21-27 21 27 25-17-8 38c-22-7-54-7-76 0z"/><g fill="#fff" fill-opacity=".75"><circle cx="100" cy="50" r="5"/><circle cx="78" cy="53" r="3.5"/><circle cx="122" cy="53" r="3.5"/></g>"##,
            ),
            seasonal(
                "winter",
                choice(
                    "santa",
                    "Weihnachtsmütze",
                    r##"<path fill="#c4302b" d="M54 70C52 38 74 20 104 20c30 0 52 18 58 54l-14 2c-3-12-7-19-13-24 5 6 9 12 11 18z"/><path fill="none" stroke="#000" stroke-opacity=".2" stroke-width="3" stroke-linecap="round" d="M135 52c-6-6-13-10-21-12"/><g fill="#fff"><circle cx="156" cy="82" r="11"/><rect x="48" y="60" width="104" height="19" rx="9.5"/></g><path fill="none" stroke="#000" stroke-opacity=".12" stroke-width="2.5" stroke-linecap="round" d="M62 72q5 3 10 0M94 73q6 3 12 0M126 72q5 3 10 0M151 87q5 3 10 0"/>"##,
                ),
            ),
            seasonal(
                "winter",
                choice(
                    "winter_beanie",
                    "Winterhaube",
                    r##"<circle fill="#fff" cx="100" cy="20" r="13"/><path fill="none" stroke="#000" stroke-opacity=".15" stroke-width="2" stroke-linecap="round" d="M94 16l3 4M104 13l-1 5M106 23l-4-2M96 26l2-3"/><path d="M54 70C50 38 74 25 100 25s50 13 46 45z"/><path fill="none" stroke="#fff" stroke-width="3" stroke-linejoin="round" d="M59 47l8-6 8 6 8-6 9 6 8-6 8 6 9-6 8 6 8-6 8 6"/><path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="M76 50v8M72.5 52l7 4M79.5 52l-7 4M100 50v8M96.5 52l7 4M103.5 52l-7 4M124 50v8M120.5 52l7 4M127.5 52l-7 4"/><rect fill="#fff" x="50" y="60" width="100" height="18" rx="8"/><path stroke="#000" stroke-opacity=".12" stroke-width="2.5" stroke-linecap="round" d="M62 64v10M74 64v10M87 64v10M100 64v10M113 64v10M126 64v10M138 64v10"/>"##,
                ),
            ),
            seasonal(
                "pride",
                choice(
                    "rainbow_beanie",
                    "Regenbogenhaube",
                    r##"<circle fill="#fff" cx="100" cy="21" r="11"/><path fill="#e50000" d="M54 70C50 38 74 25 100 25S150 38 146 70z"/><path fill="#ff8d00" d="M60.9 70C57.5 42.8 77.9 31.8 100 31.8S142.5 42.8 139.1 70z"/><path fill="#ffee00" d="M67.8 70C65 47.6 81.8 38.5 100 38.5S135 47.6 132.2 70z"/><path fill="#028121" d="M74.7 70C72.5 52.4 85.7 45.2 100 45.2S127.5 52.4 125.3 70z"/><path fill="#004cff" d="M81.6 70C80 57.2 89.6 52 100 52S120 57.2 118.4 70z"/><path fill="#770088" d="M88.5 70C87.5 62 93.5 58.8 100 58.8S112.5 62 111.5 70z"/><rect fill="#770088" x="50" y="60" width="100" height="18" rx="8"/><rect fill="#fff" fill-opacity=".3" x="50" y="60" width="100" height="18" rx="8"/>"##,
                ),
            ),
            seasonal(
                "pride",
                choice(
                    "rainbow_headband",
                    "Regenbogen-Schweißband",
                    r##"<path fill="#e50000" d="M57 82L61 65C86 57 114 57 139 65L143 82c-26-8-60-8-86 0z"/><path fill="#ff8d00" d="M57 82L60.3 67.8C85.3 59.8 114.7 59.8 139.7 67.8L143 82c-26-8-60-8-86 0z"/><path fill="#ffee00" d="M57 82L59.7 70.7C84.7 62.7 115.3 62.7 140.3 70.7L143 82c-26-8-60-8-86 0z"/><path fill="#028121" d="M57 82L59 73.5C84 65.5 116 65.5 141 73.5L143 82c-26-8-60-8-86 0z"/><path fill="#004cff" d="M57 82L58.3 76.3C83.3 68.3 116.7 68.3 141.7 76.3L143 82c-26-8-60-8-86 0z"/><path fill="#770088" d="M57 82L57.7 79.2C82.7 71.2 117.3 71.2 142.3 79.2L143 82c-26-8-60-8-86 0z"/>"##,
                ),
            ),
        ],
    },
    Part {
        name: "headwear_color",
        label: "Farbe der Kopfbedeckung",
        default: "green",
        choices: CLOTH,
    },
    Part {
        name: "shirt",
        label: "Oberteil",
        default: "tee",
        choices: &[
            choice(
                "tee",
                "T-Shirt",
                r##"<path d="M24 202c0-32 22-43 58-48 6 14 30 14 36 0 36 5 58 16 58 48z"/><path fill="none" stroke="#000" stroke-opacity=".2" stroke-width="4" d="M82 154c6 14 30 14 36 0"/>"##,
            ),
            choice(
                "vneck",
                "V-Ausschnitt",
                r##"<path d="M24 202c0-32 22-43 58-48l18 28 18-28c36 5 58 16 58 48z"/><path fill="none" stroke="#000" stroke-opacity=".2" stroke-width="4" d="M82 154l18 28 18-28"/>"##,
            ),
            choice(
                "pi",
                "T-Shirt mit Pi",
                r##"<path d="M24 202c0-32 22-43 58-48 6 14 30 14 36 0 36 5 58 16 58 48z"/><path fill="none" stroke="#fff" stroke-width="4" stroke-linecap="round" d="M86 176q2-3 6-3h23M95 174c0 9-1 14-5 19M107 174v14q0 5 6 4"/>"##,
            ),
            choice(
                "stripes",
                "gestreift",
                r##"<path d="M24 202c0-32 22-43 58-48 6 14 30 14 36 0 36 5 58 16 58 48z"/><path fill="#fff" fill-opacity=".8" d="M44 168h112l9 8H35zM28 186h144l3 8H25z"/>"##,
            ),
            layered(
                "hoodie",
                "Kapuzenpulli",
                r##"<path d="M24 202c0-32 22-43 54-50 6 20 38 20 44 0 32 7 54 18 54 50z"/><path fill="none" stroke="#000" stroke-opacity=".25" stroke-width="4" d="M78 152c6 20 38 20 44 0"/><path stroke="#fff" stroke-width="3" stroke-linecap="round" d="M88 168v18M112 168v18"/>"##,
                r##"<path d="M100 116c-34 0-46 20-42 46h84c4-26-8-46-42-46z"/><path fill="#000" fill-opacity=".25" d="M100 116c-34 0-46 20-42 46h84c4-26-8-46-42-46z"/>"##,
            ),
            choice(
                "collar",
                "Hemd",
                r##"<path d="M24 202c0-32 22-43 58-48l18 20 18-20c36 5 58 16 58 48z"/><path fill="#fff" fill-opacity=".45" d="M82 149l18 25-15 13-13-32zM118 149l-18 25 15 13 13-32z"/><path stroke="#000" stroke-opacity=".25" stroke-width="2" d="M100 174v28"/><circle fill="#fff" cx="100" cy="190" r="2.5"/>"##,
            ),
            choice(
                "jacket",
                "Sakko",
                r##"<path fill="#fff" d="M80 153l20 20 20-20 8 49H72z"/><path fill="#a63232" d="M94 172h12l-3 8 5 22H92l5-22z"/><path d="M24 202c0-32 22-43 56-49l16 49zM176 202c0-32-22-43-56-49l-16 49z"/><path fill="#000" fill-opacity=".25" d="M80 153l16 49-24-26 7-4-10-8zM120 153l-16 49 24-26-7-4 10-8z"/>"##,
            ),
        ],
    },
    Part {
        name: "shirt_color",
        label: "Farbe des Oberteils",
        default: "blue",
        choices: CLOTH,
    },
    Part {
        name: "background",
        label: "Hintergrund",
        default: "mint",
        choices: &[
            choice("mint", "Mint", "#cfe8db"),
            choice("sky", "Himmelblau", "#cfe3f7"),
            choice("lilac", "Flieder", "#ded5f2"),
            choice("rose", "Rosa", "#f8d5dc"),
            choice("peach", "Pfirsich", "#fbdcc0"),
            choice("lemon", "Zitrone", "#f8edb5"),
            choice("grey", "Grau", "#dde2e0"),
            choice("board", "Tafelgrün", "#1d4a3a"),
        ],
    },
];

const CLOTH: &[Choice] = &[
    choice("green", "grün", "#1f7a58"),
    choice("blue", "blau", "#3466b0"),
    choice("red", "rot", "#c4403a"),
    choice("orange", "orange", "#e58a34"),
    choice("yellow", "gelb", "#ecc443"),
    choice("purple", "violett", "#7a51a8"),
    choice("pink", "rosa", "#e088ad"),
    choice("white", "weiß", "#f4f4f1"),
    choice("grey", "grau", "#87908c"),
    choice("black", "schwarz", "#2c2f33"),
];

/// Neck, ears, head and nose
const HEAD: &str = r##"<path d="M84 122h32v31l14 6-30 32-30-32 14-6z"/><path fill="#000" fill-opacity=".15" d="M84 134c8 8 24 8 32 0v6c-8 9-24 9-32 0z"/><circle cx="59" cy="96" r="9"/><circle cx="141" cy="96" r="9"/><path d="M58 88c0-28 18-42 42-42s42 14 42 42c0 32-18 52-42 52S58 120 58 88z"/><path fill="none" stroke="#000" stroke-opacity=".25" stroke-width="2.5" stroke-linecap="round" d="M100 95q-6 11 1 11"/>"##;

/// These sit on the hair; the others press it down.
const ON_TOP_OF_HAIR: [&str; 5] = [
    "none",
    "headband",
    "rainbow_headband",
    "headphones",
    "crown",
];

/// The chosen value of every part. Unknown ones never get in, see [`Look::new`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "BTreeMap<String, String>")]
pub struct Look(BTreeMap<String, String>);

impl From<BTreeMap<String, String>> for Look {
    fn from(chosen: BTreeMap<String, String>) -> Self {
        Self::new(&chosen)
    }
}

impl Default for Look {
    fn default() -> Self {
        Self::new(&BTreeMap::new())
    }
}

impl Look {
    /// Missing or unknown choices become the default ones.
    #[must_use]
    pub fn new(chosen: &BTreeMap<String, String>) -> Self {
        let pick = |part: &Part| {
            let value = chosen.get(part.name).map(String::as_str);
            let known = part.choices.iter().find(|c| Some(c.value) == value);
            known.map_or(part.default, |c| c.value).to_string()
        };
        Self(
            PARTS
                .iter()
                .map(|part| (part.name.to_string(), pick(part)))
                .collect(),
        )
    }

    /// What a user picks in the editor. Choices of another season become the default
    /// ones, unless the `saved` picture has them already.
    #[must_use]
    pub fn pick(chosen: &BTreeMap<String, String>, season: Option<&str>, saved: &Self) -> Self {
        let mut look = Self::new(chosen);
        for part in PARTS {
            let choice = part
                .choices
                .iter()
                .find(|c| c.value == look.value(part.name));
            if !choice.is_some_and(|c| saved.may_pick(part, c, season)) {
                look = look.with(part.name, part.default);
            }
        }
        look
    }

    /// Whether the user with this saved picture can pick the choice.
    fn may_pick(&self, part: &Part, choice: &Choice, season: Option<&str>) -> bool {
        choice.season.is_none() || choice.season == season || self.value(part.name) == choice.value
    }

    fn with(&self, part: &str, value: &str) -> Self {
        let mut chosen = self.0.clone();
        chosen.insert(part.to_string(), value.to_string());
        Self(chosen)
    }

    fn value(&self, part: &str) -> &str {
        self.0.get(part).map_or("", String::as_str)
    }

    fn layers(&self, part: &str) -> (&'static str, &'static str) {
        PARTS
            .iter()
            .filter(|p| p.name == part)
            .flat_map(|p| p.choices)
            .find(|c| c.value == self.value(part))
            .map_or(("", ""), |c| (c.art, c.back))
    }

    fn art(&self, part: &str) -> &'static str {
        self.layers(part).0
    }

    /// The finished picture.
    #[must_use]
    pub fn svg(&self) -> String {
        let (hair, hair_back) = self.layers("hair");
        let (shirt, shirt_back) = self.layers("shirt");
        let headwear = self.value("headwear");
        let hair_layer = |art: &str| match headwear {
            _ if art.is_empty() => String::new(),
            "hijab" | "turban" => String::new(),
            on_top if ON_TOP_OF_HAIR.contains(&on_top) => art.to_string(),
            // An inner picture cuts off what is outside of it.
            _ => format!(
                r##"<svg y="68" width="200" height="132" viewBox="0 68 200 132">{art}</svg>"##
            ),
        };
        let background = self.art("background");
        let mut svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200"><path fill="{background}" d="M0 0h200v200H0z"/>"#
        );
        for (color, art) in [
            ("hair_color", hair_layer(hair_back).as_str()),
            ("shirt_color", shirt_back),
            ("skin", HEAD),
            ("shirt_color", shirt),
            ("hair_color", self.art("beard")),
            ("skin", self.art("face")),
            ("hair_color", hair_layer(hair).as_str()),
            ("skin", self.art("glasses")),
            ("headwear_color", self.art("headwear")),
        ] {
            if !art.is_empty() {
                let color = self.art(color);
                svg += &format!(r##"<g color="{color}" fill="currentColor">{art}</g>"##);
            }
        }
        svg + "</svg>"
    }

    /// Everything there is to choose from, for the editor. Every choice comes with
    /// its colour or with the picture as it would look with it. `season` and `saved`
    /// are those of [`Look::pick`].
    #[must_use]
    pub fn options(&self, season: Option<&str>, saved: &Self) -> Value {
        let parts = PARTS.iter().map(|part| {
            let offered = part
                .choices
                .iter()
                .filter(|c| saved.may_pick(part, c, season));
            let choices = offered.map(|c| {
                let mut look = self.with(part.name, c.value);
                if part.name == "hair" {
                    // Would hide what there is to choose.
                    look = look.with("headwear", "none");
                }
                let color = c.art.starts_with('#').then_some(c.art);
                json!({
                    "value": c.value,
                    "label": c.label,
                    "color": color,
                    "svg": color.is_none().then(|| look.svg()),
                    "chosen": self.value(part.name) == c.value,
                })
            });
            json!({
                "name": part.name,
                "label": part.label,
                "choices": choices.collect::<Vec<_>>(),
            })
        });
        parts.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_consistent() {
        for part in PARTS {
            let count = |value| part.choices.iter().filter(|c| c.value == value).count();
            assert_eq!(count(part.default), 1, "{}", part.name);
            for choice in part.choices {
                assert_eq!(count(choice.value), 1, "{} {}", part.name, choice.value);
            }
        }
        let headwear = PARTS.iter().find(|p| p.name == "headwear").unwrap();
        for value in ON_TOP_OF_HAIR {
            assert!(headwear.choices.iter().any(|c| c.value == value), "{value}");
        }
    }

    #[test]
    fn every_choice_changes_the_picture() {
        // With headwear, so that its colour shows
        let look = Look::default().with("headwear", "cap");
        for part in PARTS {
            let mut pictures: Vec<_> = part
                .choices
                .iter()
                .map(|c| look.with(part.name, c.value).svg())
                .collect();
            pictures.sort_unstable();
            pictures.dedup();
            assert_eq!(pictures.len(), part.choices.len(), "{}", part.name);
        }
    }

    #[test]
    fn unknown_choices_never_get_in() {
        let chosen = [("hair", "bob"), ("skin", "\"/><script>"), ("x", "y")]
            .map(|(part, value)| (part.to_string(), value.to_string()));
        let look = Look::new(&chosen.into());
        assert_eq!(look, Look::default().with("hair", "bob"));
        let saved = serde_json::to_value(&look).unwrap();
        assert_eq!(serde_json::from_value::<Look>(saved).unwrap(), look);
    }

    #[test]
    fn seasonal_choices_stay_after_their_season() {
        let plain = Look::default();
        for (season, other, headwear) in [
            ("winter", "pride", "santa"),
            ("winter", "pride", "winter_beanie"),
            ("pride", "winter", "rainbow_beanie"),
            ("pride", "winter", "rainbow_headband"),
        ] {
            let look = plain.with("headwear", headwear);
            let offers = |season, saved: &Look| {
                let value = format!("\"{headwear}\"");
                saved.options(season, saved).to_string().contains(&value)
            };
            assert_eq!(Look::pick(&look.0, Some(season), &plain), look);
            assert!(offers(Some(season), &plain));
            for later in [None, Some(other)] {
                assert_eq!(Look::pick(&look.0, later, &plain), plain, "{headwear}");
                assert!(!offers(later, &plain), "{headwear}");
                // Changing something else keeps it.
                let changed = look.with("hair", "bob");
                assert_eq!(Look::pick(&changed.0, later, &look), changed);
                assert!(offers(later, &look), "{headwear}");
            }
        }
    }

    #[test]
    fn headscarf_and_turban_cover_the_hair() {
        for headwear in ["hijab", "turban"] {
            let look = Look::default().with("headwear", headwear);
            let with = |hair| look.with("hair", hair).svg();
            assert_eq!(with("long"), with("none"));
        }
    }
}
