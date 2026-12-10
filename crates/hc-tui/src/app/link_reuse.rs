//! hc-tui only (`[ui.local_links] reuse_editor`): a link to a file opens
//! as a new buffer in the tab's open nvim link panel instead of a new
//! split.
//!
//! A panel's nvim listens on `/tmp/hc-tui-nvim-<uid>/<terminal>.sock`.
//! A later click runs a `machine.exec` on the panel's machine that opens
//! the file through `nvim --server … --remote-expr`. Anything that is not
//! a regular, non-image file, or a panel without a live socket (a shell,
//! an image viewer, an older panel), makes the script fail, and the click
//! falls back to the new split it would have opened anyway.

use crate::config::LocalLinksConfig;
use crate::operations::{Action, Creation};

use super::App;
use super::link_open::{LocalLink, image_patterns};

/// Panel-script lines that name the nvim socket from the panel's own
/// `HC_TERMINAL_ID` and record which nvim binary listens on it, for an
/// exec whose `PATH` may not find it.
pub(super) const LISTEN_SETUP: &str = r#"hc_sock=
if [ -n "${HC_TERMINAL_ID:-}" ]; then
  hc_dir=/tmp/hc-tui-nvim-$(id -u)
  if mkdir -p "$hc_dir" && chmod 700 "$hc_dir"; then
    hc_sock=$hc_dir/$(printf '%s' "$HC_TERMINAL_ID" | tr -c 'A-Za-z0-9_-' _).sock
    rm -f "$hc_sock"
    command -v nvim > "$hc_sock.bin" 2>/dev/null
  fi
fi
"#;

/// Whether panels run a reusable nvim: the option is on and `text` names
/// the `nvim` program.
pub(super) fn reuses_nvim(config: &LocalLinksConfig) -> bool {
    let program = config.text.split_whitespace().next().unwrap_or_default();
    config.reuse_editor && program.rsplit('/').next() == Some("nvim")
}

/// The `machine.exec` line that opens `path` in the panel's nvim. The
/// values travel as quoted `$1..$4`; the script exits non-zero whenever
/// the click should open a new split instead.
pub(super) fn reuse_line(
    config: &LocalLinksConfig,
    path: &str,
    cwd: &str,
    panel: &str,
    line: Option<u32>,
) -> String {
    let patterns = image_patterns(config);
    let image_case = if patterns.is_empty() {
        String::new()
    } else {
        format!(
            "case $(printf '%s' \"$p\" | tr '[:upper:]' '[:lower:]') in {}) exit 11 ;; esac\n",
            patterns.join("|")
        )
    };
    let script = format!(
        r#"p=$1 cwd=$2 tid=$3 line=$4
case $p in "~") p=$HOME ;; "~/"*) p=$HOME/${{p#"~/"}} ;; esac
case $p in /*) ;; *) p=$cwd/$p ;; esac
[ -f "$p" ] || exit 10
{image_case}sock=/tmp/hc-tui-nvim-$(id -u)/$(printf '%s' "$tid" | tr -c 'A-Za-z0-9_-' _).sock
[ -S "$sock" ] || exit 12
nv=$(cat "$sock.bin" 2>/dev/null)
[ -n "$nv" ] || nv=nvim
q=$(printf '%s' "$p" | sed "s/'/''/g")
expr="execute('edit ' .. fnameescape('$q'))"
[ -n "$line" ] && expr="$expr .. execute('$line')"
"$nv" --server "$sock" --remote-expr "$expr" >/dev/null 2>&1 || exit 13
"#
    );
    let line = line.map(|l| l.to_string()).unwrap_or_default();
    [script.as_str(), "hc-tui-link", path, cwd, panel, &line]
        .iter()
        .map(|arg| sh_quote(arg))
        .fold("/bin/sh -c".to_owned(), |acc, arg| acc + " " + &arg)
}

/// One single-quoted shell word.
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r#"'\''"#))
}

impl App {
    /// The tab's most recent live link panel on the clicked pane's machine
    /// other than the clicked pane — the nvim a file click reuses.
    pub(super) fn reusable_link_panel(&self, clicked: &str) -> Option<String> {
        let machine = |address: &str| address.split_once('/').map(|(m, _)| m.to_owned());
        let tab = self.projection.snapshot.focused_tab_id.as_ref()?;
        let shown = self.projection.layouts.get(tab)?.root.as_ref()?.terminals();
        self.link_panels
            .iter()
            .filter(|(address, _)| {
                address.as_str() != clicked
                    && shown.contains(address)
                    && machine(address) == machine(clicked)
            })
            .max_by_key(|(_, created_ms)| **created_ms)
            .map(|(address, _)| address.clone())
    }

    /// The reuse attempt for a click, carrying the split `creation` as its
    /// fallback, or the creation back when there is nothing to reuse.
    pub(super) fn link_reuse_action(
        &self,
        clicked: &str,
        link: &LocalLink,
        creation: Creation,
    ) -> Result<Action, Box<Creation>> {
        let config = &self.shell.local_links;
        let Some(panel) = reuses_nvim(config)
            .then(|| self.reusable_link_panel(clicked))
            .flatten()
        else {
            return Err(Box::new(creation));
        };
        let cwd = creation.params.cwd.clone().unwrap_or_default();
        let local_id = panel.rsplit('/').next().unwrap_or(&panel);
        Ok(Action::ReuseLinkPanel {
            line: reuse_line(config, &link.path, &cwd, local_id, link.line),
            machine: creation.params.on.clone(),
            panel,
            fallback: Box::new(creation),
        })
    }
}

#[cfg(test)]
#[path = "link_reuse_tests.rs"]
mod tests;
