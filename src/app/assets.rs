use crate::app::prelude::*;

pub(crate) const TENCA_ICON_ASSET: &str = "tenca/icon.png";

pub(crate) struct TencaAssets;

impl AssetSource for TencaAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == TENCA_ICON_ASSET {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/icons/tenca-128.png"
            ))));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut assets = gpui_kit::assets::AllAssets.list(path)?;
        if TENCA_ICON_ASSET.starts_with(path) {
            assets.push(SharedString::from(TENCA_ICON_ASSET));
        }
        Ok(assets)
    }
}
