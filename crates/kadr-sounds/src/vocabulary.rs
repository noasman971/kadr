//! French words for music and sounds, with the English ones the sites use, and
//! the words that mean the same.
//!
//! In a row, the first list is French, the second English. A French word, or the
//! first English one, stands for every English word of its row; the other
//! English words stand for themselves ("sad" also finds "melancholic" music,
//! "melancholic" only that). Words are written as `text::words_of` gives them,
//! in the singular; a few are two or three words long.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::text::compared_words_of;
#[cfg(test)]
use crate::text::words_of;

/// French words, then the English ones for the same thing.
type Row = (&'static [&'static str], &'static [&'static str]);

/// How many words the longest entry has.
pub(crate) const LONGEST_ENTRY_IN_WORDS: usize = 3;

/// Genres, moods, occasions and instruments.
const MUSIC_WORDS: &[Row] = &[
    // Moods.
    (
        &["triste", "tristesse", "melancolique", "melancolie"],
        &["sad", "somber", "melancholic"],
    ),
    (
        &[
            "joyeux", "joyeuse", "joie", "heureux", "heureuse", "gai", "gaie",
        ],
        &["happy", "joyful", "cheerful", "upbeat", "uplifting"],
    ),
    (
        &["entrainant", "entrainante", "rythme"],
        &["upbeat", "driving", "groovy"],
    ),
    (&["epique", "heroique"], &["epic", "heroic"]),
    (
        &["calme", "doux", "douce", "tranquille", "paisible"],
        &["calm", "calming", "peaceful", "relaxed", "soft"],
    ),
    (
        &["relaxant", "relaxante", "relaxation", "detente", "zen"],
        &["relaxing", "relaxed", "relaxation", "calming", "meditation"],
    ),
    (
        &["ambiance", "atmosphere"],
        &["ambient", "ambience", "atmospheric"],
    ),
    (&["romantique", "amour"], &["romantic", "love", "romance"]),
    (
        &[
            "peur",
            "effrayant",
            "effrayante",
            "horreur",
            "angoisse",
            "angoissant",
        ],
        &["scary", "horror", "eerie", "spooky", "creepy"],
    ),
    (
        &["suspense", "tension"],
        &["suspense", "suspenseful", "tension", "tense"],
    ),
    (
        &["mysterieux", "mysterieuse", "mystere"],
        &["mysterious", "mystery", "mystical"],
    ),
    (
        &["drole", "comique", "humour", "marrant", "rigolo"],
        &["funny", "humorous", "comedy", "comic"],
    ),
    (&["sombre"], &["dark"]),
    (
        &["motivation", "motivant", "motivante"],
        &["motivational", "inspiring", "uplifting"],
    ),
    (
        &["inspirant", "inspirante"],
        &["inspiring", "inspirational", "uplifting"],
    ),
    (
        &["energique", "energie"],
        &["energetic", "upbeat", "driving"],
    ),
    (&["nostalgie", "nostalgique"], &["nostalgic", "nostalgia"]),
    (&["reve", "reveur"], &["dream", "dreamy"]),
    (&["mignon", "mignonne"], &["cute", "playful"]),
    (&["puissant", "puissante"], &["powerful", "epic"]),
    // Occasions and places.
    (&["mariage"], &["wedding", "romantic"]),
    (&["voyage"], &["travel", "adventure", "journey"]),
    (&["aventure"], &["adventure", "journey"]),
    (&["ete"], &["summer", "tropical"]),
    (&["plage"], &["beach", "tropical", "summer"]),
    (&["hiver"], &["winter"]),
    (&["printemps"], &["spring"]),
    (&["automne"], &["autumn"]),
    (&["noel"], &["christmas", "xmas", "holiday"]),
    (&["fete", "soiree"], &["party", "dance"]),
    (&["anniversaire"], &["birthday"]),
    (&["danse", "dansant", "dansante"], &["dance", "danceable"]),
    (&["enfant", "enfantin"], &["children", "kid", "playful"]),
    (&["berceuse"], &["lullaby"]),
    (&["nuit"], &["night"]),
    (&["espace"], &["space"]),
    (&["combat", "bataille"], &["battle", "fight", "war"]),
    (&["guerre"], &["war", "battle"]),
    (&["sport"], &["sport", "workout", "energetic"]),
    (&["medieval", "medievale", "moyen age"], &["medieval"]),
    (
        &["jeu video", "jeux video"],
        &["video game", "8bit", "chiptune"],
    ),
    (&["bande annonce"], &["trailer", "cinematic", "epic"]),
    (
        &["cinema", "film", "cinematique"],
        &["cinematic", "film", "soundtrack"],
    ),
    (&["entreprise"], &["corporate"]),
    (&["cuisine"], &["cooking"]),
    (&["generique"], &["intro", "theme"]),
    // Decades. Their sound, for a site that does not write the years.
    (
        &["annee 20", "annee folle"],
        &["1920s", "20s", "charleston", "ragtime"],
    ),
    (
        &["annee 50"],
        &["50s", "1950s", "fifties", "rock and roll", "rockabilly"],
    ),
    (&["annee 60"], &["60s", "1960s", "sixties", "surf"]),
    (&["annee 70"], &["70s", "1970s", "seventies", "disco"]),
    (
        &["annee 80"],
        &["80s", "1980s", "eighties", "synthwave", "retrowave"],
    ),
    (&["annee 90"], &["90s", "1990s", "nineties", "eurodance"]),
    (&["annee 2000"], &["2000s", "00s"]),
    // Genres.
    (&[], &["lofi", "chillhop"]),
    (&[], &["chill", "chillout", "ambient", "lounge"]),
    (&[], &["hiphop"]),
    (&[], &["rap", "hiphop"]),
    (&[], &["trap"]),
    (&[], &["triphop"]),
    (
        &["electro", "electronique"],
        &["electronic", "electro", "electronica", "edm"],
    ),
    (&[], &["techno"]),
    (&[], &["house"]),
    (&[], &["dubstep"]),
    (&["dnb"], &["drum and bass", "dnb"]),
    (&[], &["synthwave", "retrowave"]),
    (&[], &["rock"]),
    (&[], &["metal"]),
    (&[], &["punk"]),
    (&[], &["pop"]),
    (&[], &["indie"]),
    (&["folklore"], &["folk"]),
    (&[], &["country"]),
    (&[], &["western"]),
    (&[], &["blues"]),
    (&[], &["jazz", "jazzy"]),
    (&[], &["swing"]),
    (&[], &["funk", "funky"]),
    (&[], &["soul"]),
    (&["r b"], &["rnb", "r b"]),
    (&[], &["disco"]),
    (&[], &["reggae"]),
    (&["latino", "latine"], &["latin"]),
    (&[], &["salsa"]),
    (&[], &["bossa nova", "bossa"]),
    (
        &["africain", "africaine", "afro"],
        &["african", "afro", "afrobeat"],
    ),
    (&["oriental", "orientale", "arabe"], &["oriental", "arabic"]),
    (&["asiatique"], &["asian"]),
    (&["japonais", "japonaise"], &["japanese"]),
    (&["indien", "indienne"], &["indian"]),
    (
        &["celtique", "irlandais", "irlandaise"],
        &["celtic", "irish"],
    ),
    (&["classique"], &["classical", "orchestral"]),
    (&["orchestre"], &["orchestral", "orchestra"]),
    (&["acoustique"], &["acoustic"]),
    (
        &["sans parole", "sans voix", "sans chant", "instrumentale"],
        &["instrumental"],
    ),
    (&[], &["retro", "vintage"]),
    (&[], &["ambient", "ambience", "atmospheric", "chillout"]),
    // Instruments.
    (&[], &["piano"]),
    (&["guitare"], &["guitar"]),
    (&["batterie"], &["drum", "drum kit", "percussion"]),
    (&["basse"], &["bass"]),
    (&["violon"], &["violin", "string"]),
    (&["violoncelle"], &["cello"]),
    (&["flute"], &["flute"]),
    (&["trompette"], &["trumpet"]),
    (&["saxo", "saxophone"], &["sax", "saxophone"]),
    (&["harpe"], &["harp"]),
    (&["orgue"], &["organ"]),
    (&["accordeon"], &["accordion"]),
    (&["choeur", "chorale"], &["choir", "choral"]),
    (&["cordes"], &["string"]),
    (&["synthe", "synthetiseur"], &["synth", "synthesizer"]),
];

/// Noises, by what makes them.
const EFFECT_WORDS: &[Row] = &[
    // People.
    (
        &["applaudissement", "applaudir"],
        &["applause", "applaud", "applauding", "clapping", "clap"],
    ),
    (&["rire", "rigoler"], &["laugh", "laughter", "laughing"]),
    (&["foule", "public"], &["crowd", "audience"]),
    (&["acclamation"], &["cheer", "cheering"]),
    (&["cri", "hurlement"], &["scream", "yell", "shout"]),
    (&["pleur", "pleurer"], &["crying", "cry", "sob"]),
    (&["bebe"], &["baby"]),
    (&["toux"], &["cough"]),
    (&["ronflement"], &["snore", "snoring"]),
    (&["coeur", "battement de coeur"], &["heartbeat", "heart"]),
    (
        &["pas", "bruit de pas"],
        &["footsteps", "footstep", "walking"],
    ),
    (&["coup", "coup de poing"], &["punch", "hit", "impact"]),
    (&["choc"], &["impact", "hit", "crash"]),
    (&["gifle"], &["slap"]),
    (
        &["respiration", "respirer", "respire"],
        &["breathing", "breath"],
    ),
    (&["bisou", "baiser"], &["kiss"]),
    (&["chuchotement", "chuchoter"], &["whisper", "whispering"]),
    (&["voix"], &["voice", "vocal"]),
    (
        &["conversation", "parler", "discussion"],
        &["conversation", "talk", "talking", "chatting", "walla"],
    ),
    (&["huee"], &["boo"]),
    (&["baillement"], &["yawn"]),
    (&["eternuement"], &["sneeze"]),
    (&["rot"], &["burp"]),
    (&["pet", "prout"], &["fart"]),
    (&["marcher"], &["walking", "footsteps", "walk"]),
    (&["courir", "course"], &["running", "run"]),
    (&["chute", "tomber", "tombe"], &["fall", "falling", "drop"]),
    // Weather and nature.
    (&["tonnerre"], &["thunder", "thunderstorm"]),
    (&["orage", "tempete"], &["storm", "thunder", "thunderstorm"]),
    (&["eclair", "foudre"], &["lightning", "thunder"]),
    (&["pluie"], &["rain"]),
    (&["vent"], &["wind"]),
    (
        &["mer", "ocean", "vague"],
        &["sea", "ocean", "wave", "surf"],
    ),
    (&["eau"], &["water"]),
    (&["riviere", "ruisseau"], &["river", "stream", "creek"]),
    (&["feu", "incendie"], &["fire"]),
    (&["foret"], &["forest", "jungle"]),
    (&["cascade"], &["waterfall"]),
    (&["goutte"], &["drip", "drop"]),
    (&["neige"], &["snow"]),
    (
        &["tremblement de terre", "grondement"],
        &["earthquake", "rumble"],
    ),
    (&["plouf", "eclaboussure"], &["splash"]),
    // Animals.
    (&["chien", "aboiement"], &["dog", "bark", "barking"]),
    (&["aboie", "aboyer"], &["bark", "barking"]),
    (&["chat", "miaulement"], &["cat", "meow"]),
    (&["miaule", "miauler"], &["meow"]),
    (&["grognement", "grogne", "grogner"], &["growl", "growling"]),
    (&["oiseau", "oiseaux"], &["bird"]),
    (&["cheval", "chevaux"], &["horse"]),
    (&["vache"], &["cow"]),
    (&["coq"], &["rooster"]),
    (&["poule", "poulet"], &["chicken", "hen"]),
    (&["canard"], &["duck"]),
    (&["cochon"], &["pig"]),
    (&["mouton", "brebis", "agneau"], &["sheep", "lamb"]),
    (&["chevre"], &["goat"]),
    (&["ferme"], &["farm", "barnyard"]),
    (&["loup"], &["wolf", "wolves"]),
    (&["lion"], &["lion"]),
    (&["tigre"], &["tiger"]),
    (&["ours"], &["bear"]),
    (&["elephant"], &["elephant"]),
    (&["singe"], &["monkey", "chimpanzee"]),
    (&["grenouille", "crapaud"], &["frog", "toad"]),
    (&["serpent"], &["snake"]),
    (&["hibou", "chouette"], &["owl"]),
    (&["corbeau"], &["raven", "crow"]),
    (&["mouette"], &["seagull", "gull"]),
    (&["baleine"], &["whale"]),
    (&["insecte"], &["insect", "cricket"]),
    (&["grillon"], &["cricket"]),
    (
        &["mouche", "moustique"],
        &["mosquito", "housefly", "insect"],
    ),
    (&["abeille", "guepe"], &["bee", "wasp"]),
    (&["animal", "animaux"], &["animal"]),
    // Vehicles and the street.
    (&["voiture"], &["car", "auto", "automobile"]),
    (&["moteur"], &["engine", "motor"]),
    (&["klaxon"], &["horn", "honk"]),
    (&["moto"], &["motorcycle"]),
    (&["camion"], &["truck"]),
    (&["avion"], &["airplane", "plane", "aircraft"]),
    (&["helicoptere"], &["helicopter"]),
    (&["bateau"], &["boat", "ship"]),
    (&["sous marin"], &["submarine"]),
    (&["velo", "bicyclette"], &["bicycle", "bike"]),
    (&["metro"], &["subway"]),
    (&["gare"], &["train station", "station"]),
    (&["aeroport"], &["airport"]),
    (&["fusee"], &["rocket"]),
    (
        &["vaisseau spatial", "soucoupe volante"],
        &["spaceship", "spacecraft"],
    ),
    (
        &["frein", "freinage", "derapage"],
        &["skid", "brake", "tire"],
    ),
    (&["accident"], &["crash"]),
    (&["sirene"], &["siren"]),
    (&["circulation", "trafic", "rue"], &["traffic", "street"]),
    (&["ville"], &["city", "traffic", "street"]),
    // The house and the office.
    (&["porte"], &["door"]),
    (&["ouvre", "ouvrir"], &["open", "opening", "unlocking"]),
    (&["se ferme", "fermer"], &["close", "closing", "shut"]),
    (
        &["claque", "claquer", "claquement"],
        &["slam", "slamming", "bang"],
    ),
    (
        &["grincement", "grince", "grincer", "grincant", "grincante"],
        &["creak", "creaking", "creaky", "squeak", "squeaky"],
    ),
    (&["frapper", "toc toc"], &["knock", "knocking"]),
    (&["cle"], &["key"]),
    (&["escalier"], &["stairs"]),
    (&["ascenseur"], &["elevator"]),
    (&["robinet"], &["faucet", "sink"]),
    (&["chasse d eau", "toilette"], &["toilet", "flush"]),
    (&["aspirateur"], &["vacuum"]),
    (&["perceuse"], &["drill"]),
    (&["vaisselle"], &["dishes"]),
    (&["bouteille"], &["bottle"]),
    (&["ecole"], &["school"]),
    (&["bureau"], &["office"]),
    (&["fermeture eclair"], &["zipper"]),
    (&["verre"], &["glass"]),
    (
        &["casse", "casser", "brise"],
        &["break", "breaking", "smash", "crash"],
    ),
    (&["sonnette"], &["doorbell", "door bell", "bell"]),
    (&["telephone"], &["phone", "telephone"]),
    (&["sonnerie"], &["ring", "ringing", "bell"]),
    (&["cloche", "clochette"], &["bell"]),
    (&["ding"], &["ding", "chime", "bell"]),
    (&["bip"], &["beep", "blip"]),
    (
        &["notification", "message recu"],
        &["notification", "ding", "chime", "beep"],
    ),
    (
        &["horloge", "tic tac", "montre"],
        &["clock", "tick", "ticking"],
    ),
    (&["alarme"], &["alarm"]),
    (&["reveil"], &["alarm clock", "alarm"]),
    (&["clic"], &["click"]),
    (&["bouton"], &["button", "click"]),
    (&["clavier"], &["keyboard", "typing", "typewriter"]),
    (&["machine a ecrire"], &["typewriter", "typing"]),
    (&["appareil photo"], &["camera", "shutter"]),
    (&["photo"], &["camera", "shutter"]),
    (&["papier"], &["paper"]),
    (&["piece", "monnaie", "argent"], &["coin", "money", "cash"]),
    (
        &["caisse enregistreuse", "tiroir caisse"],
        &["cash register", "cash"],
    ),
    (&["marteau"], &["hammer"]),
    (&["scie"], &["saw"]),
    (&["bois"], &["wood", "wooden"]),
    (&["machine", "usine"], &["machine", "factory"]),
    // Cinema.
    (
        &["whoosh", "souffle"],
        &["whoosh", "whooshing", "swish", "swoosh"],
    ),
    (
        &["transition"],
        &["transition", "whoosh", "swish", "swoosh"],
    ),
    (&["riser", "montee"], &["riser", "rise", "swell"]),
    (
        &["glitch", "bug", "parasite"],
        &["glitch", "static", "electronic"],
    ),
    (&["dessin anime"], &["cartoon"]),
    (&["boum"], &["boom", "explosion", "blast"]),
    (&["bombe"], &["bomb"]),
    (&["canon"], &["cannon"]),
    (&["mitrailleuse"], &["machine gun"]),
    (&["fleche"], &["arrow"]),
    (&["fouet"], &["whip"]),
    (
        &["explosion", "exploser"],
        &["explosion", "explode", "blast"],
    ),
    (
        &["coup de feu", "tir", "pistolet", "fusil"],
        &["gunshot", "gun", "pistol", "rifle"],
    ),
    (&["epee"], &["sword"]),
    (
        &["feu d artifice", "feux d artifice"],
        &["fireworks", "firework"],
    ),
    (
        &["electricite", "etincelle"],
        &["electric", "electrical", "spark"],
    ),
    (&["magie", "magique"], &["magic", "magical"]),
    (&["monstre"], &["monster", "creature"]),
    (&["extraterrestre"], &["alien"]),
    (&["dinosaure"], &["dinosaur"]),
    (&["fantome"], &["ghost"]),
    (&["sifflet", "sifflement"], &["whistle"]),
    (&["roulement de tambour"], &["drum roll"]),
    (&["tambour"], &["drum"]),
    (&["bulle"], &["bubble"]),
    (&["erreur"], &["error", "buzzer"]),
    (&["victoire", "gagner"], &["fanfare", "win"]),
    (&["boxe"], &["boxing", "punch"]),
];

/// Words that say nothing of what is looked for: left out as long as another
/// word remains. French and English.
const FILLER_WORDS: &[&str] = &[
    "a",
    "an",
    "and",
    "au",
    "audio",
    "aux",
    "avec",
    "background",
    "bruit",
    "bruitage",
    "ce",
    "chanson",
    "copyright",
    "d",
    "dans",
    "de",
    "des",
    "droit",
    "du",
    "effect",
    "effet",
    "en",
    "et",
    "fond",
    "for",
    "free",
    "gratuit",
    "gratuite",
    "in",
    "l",
    "la",
    "le",
    "les",
    "libre",
    "ma",
    "mes",
    "mon",
    "morceau",
    "music",
    "musique",
    "my",
    "no",
    "of",
    "on",
    "ou",
    "par",
    "pour",
    "qui",
    "s",
    "sans",
    "se",
    "sfx",
    "son",
    "song",
    "sound",
    "style",
    "sur",
    "the",
    "tiktok",
    "to",
    "un",
    "une",
    "video",
    "with",
    "youtube",
];

/// What a word, or a few, stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Meaning {
    /// The English words to look for besides the ones typed.
    pub(crate) english: &'static [&'static str],
    /// A genre, a mood, an occasion or an instrument, not a noise.
    pub(crate) is_style: bool,
}

/// What `words` (compared as `text::compared_words_of` gives them) stand for,
/// when the table has them.
pub(crate) fn meaning_of(words: &[String]) -> Option<Meaning> {
    static MEANINGS: OnceLock<HashMap<String, Meaning>> = OnceLock::new();
    MEANINGS
        .get_or_init(all_meanings)
        .get(&words.join(" "))
        .copied()
}

fn all_meanings() -> HashMap<String, Meaning> {
    let rows = || {
        MUSIC_WORDS
            .iter()
            .map(|row| (row, true))
            .chain(EFFECT_WORDS.iter().map(|row| (row, false)))
    };
    let mut meanings = HashMap::new();
    // French first: "tension" is the suspense row's, whatever comes after.
    for ((french, english), is_style) in rows() {
        for word in french.iter().chain(english.first()) {
            meanings
                .entry(compared_words_of(word).join(" "))
                .or_insert(Meaning { english, is_style });
        }
    }
    // The other English words are known, but stand for themselves alone.
    for ((_, english), is_style) in rows() {
        for word in english.iter().skip(1) {
            meanings
                .entry(compared_words_of(word).join(" "))
                .or_insert(Meaning {
                    english: &[],
                    is_style,
                });
        }
    }
    meanings
}

/// Whether `word` says nothing of what is looked for.
pub(crate) fn is_filler(word: &str) -> bool {
    FILLER_WORDS.contains(&word)
}

/// Every English word of the tables, as they are written in a request.
#[cfg(test)]
pub(crate) fn all_entries() -> impl Iterator<Item = &'static str> {
    MUSIC_WORDS
        .iter()
        .chain(EFFECT_WORDS)
        .flat_map(|(french, english)| french.iter().chain(english.iter()))
        .copied()
}

/// Whether [`words_of`] gives `entry` back as it is written.
#[cfg(test)]
pub(crate) fn is_written_as_compared(entry: &str) -> bool {
    words_of(entry).join(" ") == entry
}
