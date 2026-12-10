//! hc-tui only: `[ui.local_links]` — modifier-click an OSC 8 link to a
//! local path and open it in a side split: a shell for a folder, an
//! image viewer for an image, an editor for anything else.

use serde::Deserialize;

/// Which mouse modifier turns a click on a link into the open gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkModifier {
    #[default]
    Ctrl,
    Alt,
    /// Ctrl+Alt together.
    CtrlAlt,
    /// A bare click opens links (the pane app never sees it).
    None,
}

impl<'de> Deserialize<'de> for LinkModifier {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Ok(Self::Ctrl),
            "alt" | "option" => Ok(Self::Alt),
            "ctrl+alt" | "alt+ctrl" | "control+option" | "option+control" => Ok(Self::CtrlAlt),
            "" | "none" | "off" => Ok(Self::None),
            _ => Err(serde::de::Error::custom(
                "local_links.modifier must be ctrl, alt, ctrl+alt or none",
            )),
        }
    }
}

/// Where the side panel opens relative to the clicked pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkSplit {
    #[default]
    Right,
    Down,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LocalLinksConfig {
    /// Turn the gesture on. Default: false.
    pub enabled: bool,
    /// The modifier held while clicking. Default: "ctrl".
    pub modifier: LinkModifier,
    /// Side of the clicked pane the panel opens on. Default: "right".
    pub split: LinkSplit,
    /// Shell line run inside a clicked folder. Empty: the login `$SHELL`.
    pub directory: String,
    /// Command a text or other file is appended to. Default: "nvim".
    pub text: String,
    /// Command an image is appended to. Empty: the first of `chafa`,
    /// `timg`, `viu` or `kitten icat` found on the machine, waiting for a key.
    pub image: String,
    /// File extensions (case-insensitive, no dot) opened with `image`.
    pub image_extensions: Vec<String>,
    /// When `text` is `nvim` and a link panel is already open in the tab,
    /// open the next file as a buffer in it instead of a new split.
    /// Default: true.
    pub reuse_editor: bool,
}

impl Default for LocalLinksConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            modifier: LinkModifier::Ctrl,
            split: LinkSplit::Right,
            directory: String::new(),
            text: "nvim".into(),
            image: String::new(),
            image_extensions: ["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff"]
                .map(String::from)
                .to_vec(),
            reuse_editor: true,
        }
    }
}
