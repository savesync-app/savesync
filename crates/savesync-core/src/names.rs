//! Title helpers: matching the same game across launchers, emulators and recomps.

/// Turns a ROM/No-Intro style or store title into a comparable key.
///
/// `Legend of Zelda, The - Majora's Mask (USA) [!]` → `the legend of zelda majoras mask`
/// `The Legend of Zelda™: Majora’s Mask` → `the legend of zelda majoras mask`
pub fn normalize_title(input: &str) -> String {
    let cleaned = clean_rom_title(input);
    let mut out = String::with_capacity(cleaned.len());
    let mut last_space = true;
    for ch in cleaned.chars() {
        let ch = match ch {
            '&' => {
                if !last_space {
                    out.push(' ');
                }
                out.push_str("and");
                last_space = false;
                continue;
            }
            '\'' | '’' | '‘' | '™' | '®' | '©' => continue,
            c => c,
        };
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

/// Removes `(USA)`, `[!]`, `(Rev 1)` etc., moves a trailing ", The" to the front, and writes the
/// No-Intro subtitle dash as the colon the box has: `The Legend of Zelda: Majora's Mask`.
pub fn clean_rom_title(input: &str) -> String {
    clean_rom_title_dashed(input).replace(" - ", ": ")
}

fn clean_rom_title_dashed(input: &str) -> String {
    let mut s = String::with_capacity(input.len());
    let mut depth = 0i32;
    for ch in input.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            c if depth == 0 => s.push(c),
            _ => {}
        }
    }
    let s = s.replace('_', " ");
    let s = s.trim();
    // "Legend of Zelda, The - Majora's Mask" -> "The Legend of Zelda - Majora's Mask"
    let (first, rest) = match s.find(" - ") {
        Some(i) => (&s[..i], &s[i..]),
        None => (s, ""),
    };
    let first = first.trim();
    for article in [", The", ", A", ", An", ", Der", ", Die", ", Das"] {
        if first.len() > article.len() && first.to_lowercase().ends_with(&article.to_lowercase()) {
            let base = &first[..first.len() - article.len()];
            return format!("{} {}{}", &article[2..], base, rest).trim().to_string();
        }
    }
    s.to_string()
}

/// A title as people write it: without ™ and ®, and without the "Nintendo Switch 2 Edition" the
/// Switch title database adds (same game, same save).
/// `The Legend of Zelda™: Tears of the Kingdom – Nintendo Switch™ 2 Edition` →
/// `The Legend of Zelda: Tears of the Kingdom`.
pub fn tidy_title(input: &str) -> String {
    let s: String = input.chars().filter(|c| !matches!(c, '™' | '®' | '©')).collect();
    let mut s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = s.to_lowercase();
    for edition in ["nintendo switch 2 edition", "nintendo switch edition"] {
        if let Some(i) = lower.rfind(edition) {
            if i + edition.len() == lower.len() {
                s.truncate(i);
                s = s.trim_end_matches([' ', '-', '–', '—', ':', '(', '+']).trim_end().to_string();
                break;
            }
        }
    }
    if s.is_empty() { input.trim().to_string() } else { s }
}

pub fn title_key(system: &str, title: &str) -> String {
    format!("title:{}:{}", system, normalize_title(title))
}

/// Safe folder name for the browsable mirror on the server.
pub fn sanitize_dir_name(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    out = out.trim().trim_matches('.').to_string();
    if out.is_empty() {
        out = "Untitled".into();
    }
    out.chars().take(120).collect()
}

/// Maps RetroArch core folder names (and a few common aliases) to a system id.
pub fn system_from_core(core: &str) -> Option<&'static str> {
    let c = core.to_lowercase();
    let table: &[(&str, &str)] = &[
        ("mupen64", "n64"),
        ("parallel", "n64"),
        ("snes9x", "snes"),
        ("bsnes", "snes"),
        ("mesen-s", "snes"),
        ("mesen", "nes"),
        ("nestopia", "nes"),
        ("fceumm", "nes"),
        ("mgba", "gba"),
        ("vba", "gba"),
        ("gambatte", "gb"),
        ("sameboy", "gb"),
        ("gearboy", "gb"),
        ("genesis plus", "md"),
        ("picodrive", "md"),
        ("beetle psx", "psx"),
        ("swanstation", "psx"),
        ("duckstation", "psx"),
        ("pcsx", "psx"),
        ("melonds", "nds"),
        ("desmume", "nds"),
        ("citra", "3ds"),
        ("dolphin", "gc"),
        ("flycast", "dc"),
        ("ppsspp", "psp"),
        ("beetle saturn", "saturn"),
        ("yabause", "saturn"),
        ("pcsx2", "ps2"),
        ("lrps2", "ps2"),
    ];
    table.iter().find(|(k, _)| c.contains(k)).map(|(_, v)| *v)
}

pub fn system_label(system: &str) -> &'static str {
    match system {
        "pc" => "PC",
        "switch" => "Nintendo Switch",
        "switch2" => "Nintendo Switch 2",
        "n64" => "Nintendo 64",
        "snes" => "SNES",
        "nes" => "NES",
        "gba" => "Game Boy Advance",
        "gb" => "Game Boy",
        "nds" => "Nintendo DS",
        "3ds" => "Nintendo 3DS",
        "gc" => "GameCube",
        "wii" => "Wii",
        "x360" => "Xbox 360",
        "psx" => "PlayStation",
        "ps2" => "PlayStation 2",
        "ps3" => "PlayStation 3",
        "psp" => "PSP",
        "vita" => "PS Vita",
        "ps4" => "PlayStation 4",
        "md" => "Mega Drive",
        "dc" => "Dreamcast",
        "saturn" => "Saturn",
        _ => "Other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rom_and_store_titles_match() {
        assert_eq!(clean_rom_title("Legend of Zelda, The - Majora's Mask (USA) [!]"), "The Legend of Zelda: Majora's Mask");
        assert_eq!(clean_rom_title("Super Mario World (USA)"), "Super Mario World");
        assert_eq!(
            tidy_title("The Legend of Zelda™: Tears of the Kingdom – Nintendo Switch™ 2 Edition"),
            "The Legend of Zelda: Tears of the Kingdom"
        );
        assert_eq!(tidy_title("Pokémon™ Scarlet"), "Pokémon Scarlet");
        assert_eq!(tidy_title("Mario Kart™ 8 Deluxe"), "Mario Kart 8 Deluxe");
        assert_eq!(tidy_title("ELDEN RING"), "ELDEN RING");
        let rom = normalize_title("Legend of Zelda, The - Majora's Mask (USA) [!]");
        let store = normalize_title("The Legend of Zelda™: Majora’s Mask");
        assert_eq!(rom, "the legend of zelda majoras mask");
        assert_eq!(rom, store);
    }

    #[test]
    fn ampersand_and_spacing() {
        assert_eq!(normalize_title("Banjo & Kazooie"), "banjo and kazooie");
        assert_eq!(normalize_title("  Sonic   Unleashed "), "sonic unleashed");
    }

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_dir_name("Zelda: Majora's Mask?"), "Zelda_ Majora's Mask_");
        assert_eq!(sanitize_dir_name("..."), "Untitled");
    }
}
