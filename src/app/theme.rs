use crate::app::prelude::*;

const TENCA_THEME: &str = include_str!("../../assets/tenca-theme.json");

pub(crate) fn init(cx: &mut App) {
    let config: ThemeConfig =
        serde_json::from_str(TENCA_THEME).expect("assets/tenca-theme.json is valid");
    let config = Rc::new(config);
    Theme::update(cx, |theme| theme.apply_config(&config));
}
