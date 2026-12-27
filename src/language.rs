//! Offline language detection for meeting transcripts.
//!
//! Uses whatlang's trigram model and returns `None` when the text is too short
//! or the result is not reliable, so callers can fall back to asking the model
//! to follow the language of the meeting.

use whatlang::Lang;

pub fn detect(text: &str) -> Option<Lang> {
    let info = whatlang::detect(text)?;
    info.is_reliable().then(|| info.lang())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_languages_beyond_english_and_spanish() {
        assert_eq!(
            detect("We should freeze hiring and update the budget before Friday. I will share the notes with the team."),
            Some(Lang::Eng)
        );
        assert_eq!(
            detect(
                "Tenemos que revisar el presupuesto y las notas de la reunión antes del viernes."
            ),
            Some(Lang::Spa)
        );
        assert_eq!(
            detect("Precisamos revisar o orçamento e as notas da reunião antes de sexta-feira."),
            Some(Lang::Por)
        );
        assert_eq!(
            detect(
                "Nous devons revoir le budget avec l'équipe avant vendredi. Ensuite, je vais préparer les notes de la réunion et les envoyer à tout le monde. Merci de me dire si vous avez des questions ou des remarques."
            ),
            Some(Lang::Fra)
        );
    }

    #[test]
    fn very_short_text_is_unknown() {
        assert_eq!(detect("ok"), None);
        assert_eq!(detect("12345"), None);
    }
}
