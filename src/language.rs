//! Small offline language detector for meeting transcripts.
//!
//! Covers the interface languages for now (English and Spanish). When the
//! transcript is too short or mixed the detector returns `None` so callers can
//! fall back to asking the model to follow the meeting language.

use crate::config::Language;

const ENGLISH_WORDS: &[&str] = &[
    "the", "and", "to", "of", "in", "that", "is", "it", "for", "with", "as", "was",
    "at", "by", "be", "this", "have", "from", "or", "one", "had", "not", "but",
    "what", "all", "were", "when", "we", "there", "can", "an", "your", "which",
    "their", "said", "if", "do", "will", "each", "about", "how", "up", "out",
    "they", "them", "then", "she", "he", "you", "i", "my", "our", "us", "are",
    "am", "been", "being", "has", "did", "does", "doing", "would", "could",
    "should", "may", "might", "must", "shall", "than", "too", "very", "just",
    "also", "only", "over", "under", "after", "before", "between", "into",
    "through", "during", "without", "within", "because", "while", "where",
    "who", "whom", "whose", "why", "yes", "yeah", "okay", "ok", "hello", "hi",
    "thanks", "thank", "please", "sorry", "think", "know", "need", "want",
    "going", "like", "right", "well", "so", "good", "make", "get", "see",
    "look", "let", "lets", "let's", "don't", "doesn't", "didn't", "won't",
    "can't", "isn't", "aren't", "wasn't", "weren't", "we're", "you're",
    "they're", "it's", "that's", "i'm", "i've", "we've", "they've", "you've",
    "i'll", "we'll", "they'll", "you'll", "i'd", "we'd", "they'd", "you'd",
    "here", "now", "today", "tomorrow", "yesterday", "week", "meeting",
    "team", "work", "project", "budget", "notes", "update", "share", "check",
    "first", "second", "next", "last", "new", "old", "more", "most", "some",
    "any", "every", "other", "another", "same", "different", "time", "people",
    "person", "thing", "things", "part", "way", "still", "even", "back",
    "down", "off", "again", "around", "something", "anything", "everything",
    "nothing", "someone", "anyone", "everyone",
];

const SPANISH_WORDS: &[&str] = &[
    "el", "la", "los", "las", "de", "del", "que", "y", "en", "un", "una",
    "unos", "unas", "es", "son", "por", "para", "con", "se", "lo", "le", "les",
    "su", "sus", "al", "como", "más", "pero", "este", "esta", "estos", "estas",
    "eso", "esa", "esos", "esas", "ya", "muy", "también", "cuando", "donde",
    "quien", "qué", "cómo", "porque", "sobre", "entre", "hasta", "desde",
    "hay", "ser", "está", "están", "estoy", "estamos", "tengo", "tienes",
    "tiene", "tenemos", "vamos", "hacer", "hace", "puedo", "puedes", "puede",
    "pueden", "podemos", "bien", "bueno", "buena", "gracias", "hola",
    "entonces", "ahora", "aquí", "ahí", "allí", "todo", "todos", "toda",
    "todas", "nada", "algo", "alguien", "nosotros", "ustedes", "ellos",
    "ellas", "mi", "mis", "tu", "tus", "nuestro", "nuestra", "nuestros",
    "nuestras", "otro", "otra", "otros", "otras", "mismo", "misma", "cada",
    "siempre", "nunca", "todavía", "aún", "solo", "sólo", "hoy", "mañana",
    "ayer", "semana", "reunión", "equipo", "trabajo", "proyecto",
    "presupuesto", "notas", "favor", "creo", "crees", "digo", "dice", "decir",
    "ver", "vemos", "necesitamos", "necesita", "necesito", "queremos",
    "quiero", "quieres", "voy", "vas", "va", "van", "estar", "claro", "vale",
    "perfecto", "pues", "además", "aunque", "mientras", "según", "hicimos",
    "hecho", "tema", "punto", "puntos", "primero", "segundo", "siguiente",
    "último", "nueva", "nuevo", "revisar", "compartir",
];

pub fn detect(text: &str) -> Option<Language> {
    let mut english = 0i32;
    let mut spanish = 0i32;
    for raw in text.split_whitespace() {
        let word = raw
            .trim_matches(|c: char| !c.is_alphabetic() && c != '\'' && c != '’')
            .to_lowercase();
        if word.is_empty() {
            continue;
        }
        if word.chars().any(|c| {
            matches!(c, 'ñ' | 'á' | 'é' | 'í' | 'ó' | 'ú' | 'ü' | '¿' | '¡')
        }) {
            spanish += 2;
            continue;
        }
        if ENGLISH_WORDS.contains(&word.as_str()) {
            english += 1;
        } else if SPANISH_WORDS.contains(&word.as_str()) {
            spanish += 1;
        }
    }
    let total = english + spanish;
    if total < 3 {
        return None;
    }
    let share = |score: i32| score as f32 / total as f32;
    if share(spanish) >= 0.65 {
        Some(Language::Spanish)
    } else if share(english) >= 0.65 {
        Some(Language::English)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_english_and_spanish_transcripts() {
        assert_eq!(
            detect("We should freeze hiring and update the budget before Friday. I will share the notes with the team."),
            Some(Language::English)
        );
        assert_eq!(
            detect("Tenemos que revisar el presupuesto y las notas de la reunión antes del viernes."),
            Some(Language::Spanish)
        );
        assert_eq!(
            detect("Deberiamos congelar las contrataciones y actualizar el presupuesto con el equipo."),
            Some(Language::Spanish)
        );
    }

    #[test]
    fn short_or_mixed_text_is_unknown() {
        assert_eq!(detect("hola"), None);
        assert_eq!(detect("ok"), None);
        assert_eq!(detect("we need el presupuesto and las notas"), None);
    }

    #[test]
    fn word_lists_do_not_overlap() {
        for word in ENGLISH_WORDS {
            assert!(!SPANISH_WORDS.contains(word), "shared word: {word}");
        }
    }
}
