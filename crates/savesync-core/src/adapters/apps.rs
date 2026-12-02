//! Every launcher and emulator SaveSync knows: whether it is here and where, the folders set by
//! hand and whether it is on. The desktop app's Launchers page shows this list.

use super::{emudeck, pc, recomp, retroarch, switch, ScanContext};
use crate::config::AgentConfig;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Launcher,
    Emulator,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub group: Group,
    /// The system an emulator plays.
    pub system: Option<String>,
    pub enabled: bool,
    /// Where SaveSync found it on its own.
    pub found: Vec<PathBuf>,
    /// Folders set by hand, each with whether it looks right.
    pub added: Vec<(PathBuf, bool)>,
    /// Whether a folder can be set by hand.
    pub can_add: bool,
}

impl App {
    /// Found, or in a folder set by hand that looks right.
    pub fn is_here(&self) -> bool {
        !self.found.is_empty() || self.added.iter().any(|(_, ok)| *ok)
    }
}

const LIBRARY_APPS: &[&str] = &["hydra", "ankergames"];

/// The adapter a launcher or emulator belongs to, when turning that off turns it off too.
fn adapter_of(id: &str) -> &str {
    if id == "ryujinx" || switch::YUZU_FAMILY.iter().any(|(k, _, _)| *k == id) {
        "switch"
    } else if pc::PREFIX_APPS.iter().any(|(k, _)| *k == id && *k != "steam") {
        "pc"
    } else {
        id
    }
}

/// Every launcher and emulator, in the order the app shows them, without looking for them. Wine
/// and the launchers that use it only on Linux and macOS.
pub fn catalog() -> Vec<App> {
    let app = |id: &str, name: &str, group: Group, system: Option<&str>| App {
        id: id.into(),
        name: name.into(),
        group,
        system: system.map(Into::into),
        enabled: true,
        found: Vec::new(),
        added: Vec::new(),
        can_add: id != "recomp",
    };
    let mut out = vec![app("steam", "Steam", Group::Launcher, None), app("hydra", "Hydra", Group::Launcher, None), app("ankergames", "AnkerGames", Group::Launcher, None)];
    if !cfg!(windows) {
        for (id, label) in pc::PREFIX_APPS.iter().filter(|(id, _)| !matches!(*id, "steam" | "hydra" | "ankergames")) {
            out.push(app(id, label, Group::Launcher, None));
        }
    }
    out.push(app("retroarch", "RetroArch", Group::Emulator, None));
    for (id, name) in switch::YUZU_FAMILY.iter().map(|(id, name, _)| (*id, *name)).chain([("ryujinx", "Ryujinx")]) {
        out.push(app(id, name, Group::Emulator, Some("switch")));
    }
    for (id, name, system) in emudeck::emulators() {
        out.push(app(&id, name, Group::Emulator, Some(system)));
    }
    out.push(app("emudeck", "EmuDeck", Group::Other, None));
    out.push(app("recomp", "Recomps", Group::Other, None));
    out
}

/// Every launcher and emulator with where it is here. All are looked for, also the ones that are
/// off.
pub fn list(config: &AgentConfig) -> Vec<App> {
    let mut all = config.clone();
    all.disabled_adapters.clear();
    let ctx = ScanContext::new(&all, None);

    let mut found: Vec<(String, PathBuf)> = ctx.steam.iter().map(|s| ("steam".to_string(), s.root.clone())).collect();
    for (id, data) in [("hydra", "hydralauncher"), ("ankergames", "net.ankergames.launcher")] {
        let libs: Vec<PathBuf> = ctx.launchers.libraries.iter().filter(|(l, _)| *l == id).map(|(_, d)| d.clone()).collect();
        if libs.is_empty() && ctx.launchers.installed.contains(&id) {
            found.extend(dirs::config_dir().map(|c| (id.to_string(), c.join(data))));
        }
        found.extend(libs.into_iter().map(|d| (id.to_string(), d)));
    }
    // Steam shows its own folders, not the prefixes of games added to it.
    for (label, p) in pc::wine_prefixes(&ctx) {
        if let Some((id, _)) = pc::PREFIX_APPS.iter().find(|(id, l)| *l == label && *id != "steam") {
            found.push((id.to_string(), p));
        }
    }
    found.extend(retroarch::save_dirs(&ctx).into_iter().map(|d| ("retroarch".to_string(), d)));
    found.extend(switch::found(&ctx));
    found.extend(emudeck::found(&ctx));
    found.extend(ctx.emudeck.iter().map(|d| ("emudeck".to_string(), d.saves.clone())));
    found.extend(recomp::installed(&ctx).into_iter().map(|d| ("recomp".to_string(), d)));

    let mut out = catalog();
    for app in &mut out {
        let id = app.id.as_str();
        let added_dirs = added(config, id);
        // What is in a folder set by hand (its `saves`, its prefixes) belongs to that folder.
        let mine: Vec<PathBuf> = added_dirs.iter().map(|d| canon(d)).collect();
        let mut seen = Vec::new();
        for (_, f) in found.iter().filter(|(k, _)| k == id) {
            let c = canon(f);
            if !mine.iter().any(|m| c.starts_with(m)) && !seen.contains(&c) {
                seen.push(c);
                app.found.push(f.clone());
            }
        }
        app.enabled = config.enabled(id) && config.enabled(adapter_of(id));
        app.added = added_dirs.iter().map(|d| (d.clone(), looks_right(id, d))).collect();
    }
    out
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The folders set by hand for `id`, wherever the config keeps them.
fn added(config: &AgentConfig, id: &str) -> Vec<PathBuf> {
    let mut v = config.app_dirs(id).to_vec();
    match id {
        "retroarch" => v.extend(config.retroarch_dirs.iter().cloned()),
        "wine" => v.extend(config.extra_prefixes.iter().cloned()),
        _ if LIBRARY_APPS.contains(&id) => v.extend(config.library_dirs.get(id).into_iter().flatten().cloned()),
        _ => {}
    }
    v
}

/// Whether `dir` is the kind of folder `id` needs.
pub fn looks_right(id: &str, dir: &Path) -> bool {
    match id {
        "steam" => dir.join("steamapps").is_dir(),
        "ryujinx" => dir.join("bis").is_dir(),
        _ if switch::YUZU_FAMILY.iter().any(|(k, _, _)| *k == id) => dir.join("nand").is_dir(),
        "retroarch" => dir.is_dir(),
        _ if LIBRARY_APPS.contains(&id) => dir.is_dir(),
        "emudeck" => emudeck::saves_in(dir).is_some(),
        _ if pc::PREFIX_APPS.iter().any(|(k, _)| *k == id) => !pc::prefixes_in(dir).is_empty(),
        _ => emudeck::looks_right(id, dir),
    }
}

/// Adds a folder set by hand. Hydra's and AnkerGames' are game folders, RetroArch's a `saves`
/// folder, Wine's a prefix: the config keeps those where it always did.
pub fn add_dir(config: &mut AgentConfig, id: &str, dir: PathBuf) {
    let list = match id {
        "retroarch" => &mut config.retroarch_dirs,
        "wine" => &mut config.extra_prefixes,
        _ if LIBRARY_APPS.contains(&id) => config.library_dirs.entry(id.into()).or_default(),
        _ => config.app_dirs.entry(id.into()).or_default(),
    };
    if !list.contains(&dir) {
        list.push(dir);
    }
}

pub fn remove_dir(config: &mut AgentConfig, id: &str, dir: &Path) {
    for list in [config.app_dirs.get_mut(id), config.library_dirs.get_mut(id)].into_iter().flatten() {
        list.retain(|d| d != dir);
    }
    match id {
        "retroarch" => config.retroarch_dirs.retain(|d| d != dir),
        "wine" => config.extra_prefixes.retain(|d| d != dir),
        _ => {}
    }
    config.app_dirs.retain(|_, v| !v.is_empty());
    config.library_dirs.retain(|_, v| !v.is_empty());
}

/// Turns a launcher or emulator on or off. On also turns on its adapter, if that was off.
pub fn set_enabled(config: &mut AgentConfig, id: &str, on: bool) {
    let adapter = adapter_of(id).to_string();
    config.disabled_adapters.retain(|a| a != id && !(on && *a == adapter));
    if !on {
        config.disabled_adapters.push(id.into());
    }
}

/// The launcher or emulator a source belongs to, from its kind and label.
pub fn owner(kind: &str, label: &str) -> Option<String> {
    match kind {
        "steam" | "steam-cloud" => Some("steam".into()),
        "retroarch" | "recomp" | "hydra" | "ankergames" => Some(kind.into()),
        "emudeck" => emudeck::emulator_of(label),
        "pc" | "wine" => pc::PREFIX_APPS.iter().find(|(_, l)| label.starts_with(l)).map(|(id, _)| id.to_string()),
        _ if kind == "ryujinx" || switch::YUZU_FAMILY.iter().any(|(k, _, _)| *k == kind) => Some(kind.into()),
        _ => None,
    }
}

/// How many saves each launcher and emulator has, from the sources' kinds and labels. EmuDeck
/// counts the saves of every emulator it set up.
pub fn counts<'a>(sources: impl IntoIterator<Item = (&'a str, &'a str)>) -> HashMap<String, usize> {
    let mut n = HashMap::new();
    for (kind, label) in sources {
        if let Some(id) = owner(kind, label) {
            *n.entry(id).or_default() += 1;
        }
        if kind == "emudeck" && label.starts_with("EmuDeck · ") {
            *n.entry("emudeck".into()).or_default() += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests;
