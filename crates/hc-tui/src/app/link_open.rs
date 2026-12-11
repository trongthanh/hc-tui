//! hc-tui only (`[ui.local_links]`): modifier-click an OSC 8 link that
//! names a local path and open it in a split beside the clicked pane — a
//! shell in a folder, an image viewer for an image, the editor otherwise.
//!
//! The panel runs on the clicked terminal's machine and starts in its
//! folder, so relative links resolve where the program printed them. The
//! folder/image/file decision is made by the panel's own `/bin/sh` on that
//! machine: hc-tui never stats a path that may live on another computer.

use crate::config::{LinkModifier, LinkSplit, LocalLinksConfig};
use crate::operations::Action;

use super::App;
use super::input::{MouseButton, MouseEventKind, MouseInput};
use super::mouse::contains;
use hc_vt::Mods;

/// The `$0` the panel script runs as — visible in `ps` and `hc ls`.
const SCRIPT_NAME: &str = "hc-tui-link";

/// The label that marks a link panel terminal, so any client — including
/// one started after the click — drops it from the layout when it ends.
pub(super) const LINK_PANEL_LABEL: &str = "hc-tui.link";

/// A clicked link resolved to a path on the pane's machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LocalLink {
    pub path: String,
    /// A `#L12` / `#12` fragment, exported as `HC_LINK_LINE`.
    pub line: Option<u32>,
}

/// The local path an OSC 8 URI names: `file://[host]/path` (any host —
/// the panel opens on the clicked pane's machine), `file:/path`, or a
/// scheme-less absolute, `~` or relative path. `None` for every other
/// scheme (`https:`, `mailto:` …) so those clicks stay untouched.
pub(super) fn local_link_path(uri: &str) -> Option<LocalLink> {
    let uri = uri.trim();
    if let Some(rest) = strip_prefix_ignore_case(uri, "file:") {
        let rest = match rest.strip_prefix("//") {
            Some(authority_and_path) => &authority_and_path[authority_and_path.find('/')?..],
            None => rest,
        };
        let (rest, fragment) = rest
            .split_once('#')
            .map_or((rest, None), |(p, f)| (p, Some(f)));
        let rest = rest.split_once('?').map_or(rest, |(p, _)| p);
        let path = percent_decode(rest)?;
        return (!path.is_empty()).then(|| LocalLink {
            path,
            line: fragment.and_then(fragment_line),
        });
    }
    if uri.is_empty() || has_scheme(uri) {
        return None;
    }
    Some(LocalLink {
        path: uri.to_owned(),
        line: None,
    })
}

fn strip_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// RFC 3986 `scheme ":"` — letters, digits, `+ - .`, starting with a letter.
fn has_scheme(uri: &str) -> bool {
    let Some((scheme, _)) = uri.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn fragment_line(fragment: &str) -> Option<u32> {
    let digits = fragment.strip_prefix(['L', 'l']).unwrap_or(fragment);
    let digits = digits.split(['-', ':', 'C', 'c']).next()?;
    digits.parse().ok().filter(|line| *line > 0)
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Whether the press's held modifiers are the configured gesture's.
/// Shift never matches: Shift+drag is the local selection bypass.
fn modifier_matches(modifier: LinkModifier, mods: Mods) -> bool {
    let wanted = match modifier {
        LinkModifier::Ctrl => Mods::CTRL,
        LinkModifier::Alt => Mods::ALT,
        LinkModifier::CtrlAlt => Mods::CTRL.union(Mods::ALT),
        LinkModifier::None => Mods::NONE,
    };
    mods == wanted
}

/// `/bin/sh -c <script> hc-tui-link <path>`: the path travels as `$1`,
/// never spliced into shell text.
pub(super) fn panel_argv(config: &LocalLinksConfig, path: &str) -> Vec<String> {
    vec![
        "/bin/sh".into(),
        "-c".into(),
        panel_script(config),
        SCRIPT_NAME.into(),
        path.into(),
    ]
}

/// The panel's script. The configured commands are shell text by design
/// (like `[[keys.command]]` lines); extensions are reduced to `[A-Za-z0-9]`
/// before they become `case` patterns.
pub(super) fn panel_script(config: &LocalLinksConfig) -> String {
    let directory = match config.directory.trim() {
        "" => r#"exec "${SHELL:-/bin/sh}""#.to_owned(),
        command => format!("{command}\n  exit $?"),
    };
    let image = match config.image.trim() {
        "" => DEFAULT_IMAGE_VIEWER.to_owned(),
        command => format!("{command} \"$p\""),
    };
    let text = match config.text.trim() {
        "" => r#"${EDITOR:-vi}"#,
        command => command,
    };
    // vi-family editors jump to a `#L12` fragment's line.
    let line_arg = if is_vi_family(text) {
        r#"${HC_LINK_LINE:+"+$HC_LINK_LINE"} "#
    } else {
        ""
    };
    // A reusable nvim listens on the panel's socket, so later clicks can
    // open their files in it (see `link_reuse`).
    let (listen_setup, listen_arg) = if super::link_reuse::reuses_nvim(config) {
        (
            super::link_reuse::LISTEN_SETUP,
            r#"${hc_sock:+--listen "$hc_sock"} "#,
        )
    } else {
        ("", "")
    };
    let patterns = image_patterns(config);
    let image_case = if patterns.is_empty() {
        String::new()
    } else {
        format!(
            "case $(printf '%s' \"$p\" | tr '[:upper:]' '[:lower:]') in\n  {})\n  {image}\n  exit $? ;;\nesac\n",
            patterns.join("|")
        )
    };
    format!(
        r#"hc_wait() {{ printf '\n[press enter to close] '; read -r _; }}
p=$1
case $p in "~") p=$HOME ;; "~/"*) p=$HOME/${{p#"~/"}} ;; esac
if [ ! -e "$p" ]; then
  printf 'hc-tui: %s: no such file or directory\n' "$p"
  hc_wait
  exit 1
fi
if [ -d "$p" ]; then
  cd "$p" || exit 1
  {directory}
fi
{image_case}{listen_setup}exec {text} {listen_arg}{line_arg}"$p"
"#
    )
}

/// `*.png`-style `case` patterns for the configured image extensions,
/// reduced to `[a-z0-9]` so no extension can inject shell text.
pub(super) fn image_patterns(config: &LocalLinksConfig) -> Vec<String> {
    config
        .image_extensions
        .iter()
        .map(|ext| {
            ext.trim_start_matches('.')
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .filter(|ext| !ext.is_empty())
        .map(|ext| format!("*.{ext}"))
        .collect()
}

fn is_vi_family(command: &str) -> bool {
    let program = command.split_whitespace().next().unwrap_or_default();
    let program = program.rsplit('/').next().unwrap_or(program);
    matches!(program, "vi" | "vim" | "nvim" | "gvim" | "mvim")
}

/// The default image viewer: the first common terminal viewer found,
/// holding the panel open until a key. Character-cell viewers come first
/// because the link panel must also work without a Kitty graphics host.
const DEFAULT_IMAGE_VIEWER: &str = r#"if command -v chafa >/dev/null 2>&1; then chafa -f symbols "$p"; hc_wait
  elif command -v timg >/dev/null 2>&1; then timg -pq "$p"; hc_wait
  elif command -v viu >/dev/null 2>&1; then viu -b "$p"; hc_wait
  elif command -v kitten >/dev/null 2>&1; then kitten icat --hold "$p"
  else printf 'hc-tui: no image viewer (chafa, timg, viu, kitten) for %s\n' "$p"; hc_wait
  fi"#;

impl App {
    /// The link-open gesture: a configured-modifier press on a pane cell
    /// that carries an OSC 8 local-path link opens the side panel. Returns
    /// whether the press was consumed; every other press is untouched.
    pub(super) fn try_open_local_link(&mut self, mouse: &MouseInput) -> bool {
        let Some((pane_id, link)) = self.local_link_at(mouse) else {
            return false;
        };
        self.focus_pane(pane_id.clone());
        match self.link_panel_creation(&link) {
            Ok(creation) => match self.link_reuse_action(&pane_id, &link, creation) {
                Ok(reuse) => self.submit_action(reuse),
                Err(creation) => self.submit_action(Action::Create(creation)),
            },
            Err(error) => self.show_notice("Link unavailable", &error),
        }
        true
    }

    /// The pane and local link under a gesture press, when the gesture is
    /// on, the modifiers match and the cell carries a local-path link. The
    /// right button counts too: macOS terminals may turn Ctrl+click into a
    /// secondary click.
    pub(super) fn local_link_at(&self, mouse: &MouseInput) -> Option<(String, LocalLink)> {
        let config = &self.shell.local_links;
        let button_ok = match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => true,
            MouseEventKind::Down(MouseButton::Right) => config.modifier != LinkModifier::None,
            _ => false,
        };
        if !config.enabled || !button_ok || !modifier_matches(config.modifier, mouse.mods) {
            return None;
        }
        let point = (mouse.col, mouse.row);
        let hit = self
            .hit_map
            .panes
            .iter()
            .find(|hit| contains(hit.inner_rect, point))?;
        let col = mouse.col.saturating_sub(hit.inner_rect.x);
        let viewport_row = mouse.row.saturating_sub(hit.inner_rect.y);
        let row = crate::selection::absolute_row_for_viewport(viewport_row, hit.scroll);
        let vt = self.displayed_pane(&hit.pane_id)?.vt_ref()?;
        let uri = match vt.hyperlink_uri(col, row).ok()? {
            Some(uri) => uri,
            None => self.remembered_link(&hit.pane_id, vt, row, col)?,
        };
        Some((hit.pane_id.clone(), local_link_path(&uri)?))
    }

    /// A split of the focused pane running the panel for `link`. The run
    /// is one-shot: when the shell, viewer or editor exits, the terminal is
    /// removed and the split closes.
    pub(super) fn link_panel_creation(
        &self,
        link: &LocalLink,
    ) -> Result<crate::operations::Creation, String> {
        let config = &self.shell.local_links;
        let mut creation = self.creation(Some(config.split == LinkSplit::Down), false)?;
        creation.params.argv = panel_argv(config, &link.path);
        creation.params.line = None;
        creation.params.keep = false;
        creation.params.rm = true;
        creation
            .params
            .labels
            .insert(LINK_PANEL_LABEL.into(), "1".into());
        if let Some(line) = link.line {
            creation
                .params
                .env
                .insert("HC_LINK_LINE".into(), line.to_string());
        }
        Ok(creation)
    }

    /// Link panels are one-shot (`rm`): when one's program ends, its leaf
    /// leaves the stored layout, as a `pane` command's overlay does. Left
    /// behind, the dead leaf would make every split drag in that tab fail
    /// its topology check.
    pub(super) fn reconcile_link_panels(&mut self) {
        let online = matches!(self.view.link, hc_proto::watch::Link::Online);
        for (address, term) in self.view.inventory.terminals() {
            if term.labels.contains_key(LINK_PANEL_LABEL)
                && term.state == "live"
                && term.finished_ms.is_none()
            {
                self.link_panels.insert(address.clone(), term.created_ms);
            }
        }
        if !online {
            return;
        }
        let ended = self
            .link_panels
            .iter()
            .filter(|(address, created_ms)| {
                self.view.inventory.get(address).is_none_or(|t| {
                    t.created_ms != **created_ms || t.state != "live" || t.finished_ms.is_some()
                })
            })
            .map(|(address, created_ms)| (address.clone(), *created_ms))
            .collect::<Vec<_>>();
        for (terminal, created_ms) in ended {
            self.link_panels.remove(&terminal);
            self.submit_action(Action::Forget {
                terminal,
                created_ms,
            });
        }
    }
}

#[cfg(test)]
#[path = "link_open_tests.rs"]
pub(super) mod tests;
