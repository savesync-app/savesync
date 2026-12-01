//! Turning one save format into another, so an emulator and a recomp of the same game share one
//! save. For now: the Nintendo 64.
//!
//! - An N64 recomp (N64ModernRuntime, e.g. Zelda 64: Recompiled) keeps `saves/<game>.bin`: the
//!   cartridge's save memory as is, in the N64's byte order. Its size says what it is: 512 B or
//!   2 KB EEPROM, 32 KB SRAM or 128 KB FlashRAM.
//! - RetroArch's N64 cores (Mupen64Plus-Next, ParaLLEl N64) keep one `.srm` of 296 KB: 2 KB EEPROM,
//!   four 32 KB Controller Paks, 32 KB SRAM and 128 KB FlashRAM. EEPROM and the paks are as is,
//!   SRAM and FlashRAM have each 32-bit word reversed (the core stores them like its RAM, `^ 3`).
//!   Empty parts are 0xFF.
//!
//! Only the cartridge's memory moves between them. A Controller Pak stays in the `.srm`.

/// What a source's files are, when SaveSync can convert them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveFormat {
    /// An N64 recomp: `<recomp>/<file>.bin`. `kind`: the game's save type, when known.
    N64Recomp { file: String, kind: Option<N64Kind> },
    /// RetroArch's combined N64 `.srm`.
    N64Srm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum N64Kind {
    Eeprom4k,
    Eeprom16k,
    Sram,
    Flash,
}

impl N64Kind {
    pub fn size(self) -> usize {
        match self {
            N64Kind::Eeprom4k => 0x200,
            N64Kind::Eeprom16k => 0x800,
            N64Kind::Sram => SRAM,
            N64Kind::Flash => FLASH,
        }
    }

    pub fn from_size(size: u64) -> Option<N64Kind> {
        match size {
            0x200 => Some(N64Kind::Eeprom4k),
            0x800 => Some(N64Kind::Eeprom16k),
            0x8000 => Some(N64Kind::Sram),
            0x20000 => Some(N64Kind::Flash),
            _ => None,
        }
    }

    /// From a catalog entry: "eeprom4k", "eeprom16k", "sram" or "flash".
    pub fn parse(s: &str) -> Option<N64Kind> {
        match s.to_ascii_lowercase().as_str() {
            "eeprom4k" | "eep4k" => Some(N64Kind::Eeprom4k),
            "eeprom16k" | "eep16k" => Some(N64Kind::Eeprom16k),
            "sram" => Some(N64Kind::Sram),
            "flash" | "flashram" => Some(N64Kind::Flash),
            _ => None,
        }
    }
}

const EEPROM: usize = 0x800;
const PAKS: usize = 4 * 0x8000;
const SRAM: usize = 0x8000;
const FLASH: usize = 0x20000;
const SRM_EEPROM: usize = 0;
const SRM_SRAM: usize = EEPROM + PAKS;
const SRM_FLASH: usize = SRM_SRAM + SRAM;
/// The size of RetroArch's N64 `.srm`.
pub const SRM_SIZE: usize = SRM_FLASH + FLASH;

/// A group of files in a checkpoint that SaveSync can convert, found by path and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Recomp(N64Kind),
    Srm,
}

/// Which convertible group a checkpoint file belongs to.
pub fn group_of(path: &str, size: u64) -> Option<Group> {
    let lower = path.to_ascii_lowercase();
    if lower.starts_with("<recomp>/") && lower.ends_with(".bin") {
        return N64Kind::from_size(size).map(Group::Recomp);
    }
    if lower.starts_with("<retroarch>/") && lower.ends_with(".srm") && size == SRM_SIZE as u64 {
        return Some(Group::Srm);
    }
    None
}

impl SaveFormat {
    /// The group this source's own files are in.
    pub fn group(&self) -> Group {
        match self {
            SaveFormat::N64Recomp { kind, .. } => Group::Recomp(kind.unwrap_or(N64Kind::Flash)),
            SaveFormat::N64Srm => Group::Srm,
        }
    }

    pub fn same_family(&self, g: Group) -> bool {
        matches!((self, g), (SaveFormat::N64Recomp { .. }, Group::Recomp(_)) | (SaveFormat::N64Srm, Group::Srm))
    }
}

/// The cartridge memory of an N64 game, in the N64's byte order. `None`: that part is not there.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct N64Save {
    pub eeprom: Option<Vec<u8>>,
    pub sram: Option<Vec<u8>>,
    pub flash: Option<Vec<u8>>,
}

/// Empty memory: never written (0xFF as the cores format it, or 0x00 as a recomp starts).
pub fn blank(data: &[u8]) -> bool {
    data.iter().all(|b| *b == 0xFF) || data.iter().all(|b| *b == 0)
}

/// Reverses each 32-bit word: RetroArch's SRAM and FlashRAM <-> the N64's byte order.
fn swap32(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    for w in out.as_chunks_mut::<4>().0 {
        w.reverse();
    }
    out
}

impl N64Save {
    pub fn decode(group: Group, data: &[u8]) -> Option<N64Save> {
        let keep = |d: &[u8]| (!blank(d)).then(|| d.to_vec());
        match group {
            Group::Recomp(kind) => {
                if data.len() != kind.size() {
                    return None;
                }
                let mut s = N64Save::default();
                match kind {
                    N64Kind::Eeprom4k | N64Kind::Eeprom16k => s.eeprom = keep(data),
                    N64Kind::Sram => s.sram = keep(data),
                    N64Kind::Flash => s.flash = keep(data),
                }
                Some(s)
            }
            Group::Srm => {
                if data.len() != SRM_SIZE {
                    return None;
                }
                Some(N64Save {
                    eeprom: keep(&data[SRM_EEPROM..SRM_EEPROM + EEPROM]),
                    sram: keep(&swap32(&data[SRM_SRAM..SRM_SRAM + SRAM])),
                    flash: keep(&swap32(&data[SRM_FLASH..SRM_FLASH + FLASH])),
                })
            }
        }
    }

    /// Nothing written in any part.
    pub fn is_blank(&self) -> bool {
        self.eeprom.is_none() && self.sram.is_none() && self.flash.is_none()
    }

    /// The save type it has, when only one part is written.
    pub fn kind(&self) -> Option<N64Kind> {
        match (&self.eeprom, &self.sram, &self.flash) {
            (Some(e), None, None) => Some(if blank(&e[0x200.min(e.len())..]) { N64Kind::Eeprom4k } else { N64Kind::Eeprom16k }),
            (None, Some(_), None) => Some(N64Kind::Sram),
            (None, None, Some(_)) => Some(N64Kind::Flash),
            _ => None,
        }
    }

    /// As a recomp's `.bin` of the given save type. `None` when that part is empty.
    pub fn to_recomp(&self, kind: N64Kind) -> Option<Vec<u8>> {
        let part = match kind {
            N64Kind::Eeprom4k | N64Kind::Eeprom16k => self.eeprom.as_ref()?,
            N64Kind::Sram => self.sram.as_ref()?,
            N64Kind::Flash => self.flash.as_ref()?,
        };
        let mut out = vec![0u8; kind.size()];
        let n = part.len().min(out.len());
        out[..n].copy_from_slice(&part[..n]);
        // A 4 Kbit EEPROM from a 16 Kbit area: the rest must have been empty.
        if part.len() > n && !blank(&part[n..]) {
            return None;
        }
        Some(out)
    }

    /// Written into a RetroArch `.srm` (`base`), keeping its Controller Paks and the parts this
    /// save does not have. `None` when nothing would change.
    pub fn into_srm(&self, base: &[u8]) -> Option<Vec<u8>> {
        if base.len() != SRM_SIZE {
            return None;
        }
        let mut out = base.to_vec();
        if let Some(e) = &self.eeprom {
            let n = e.len().min(EEPROM);
            out[SRM_EEPROM..SRM_EEPROM + n].copy_from_slice(&e[..n]);
        }
        if let Some(s) = &self.sram {
            out[SRM_SRAM..SRM_SRAM + SRAM].copy_from_slice(&swap32(&s[..SRAM]));
        }
        if let Some(f) = &self.flash {
            out[SRM_FLASH..SRM_FLASH + FLASH].copy_from_slice(&swap32(&f[..FLASH]));
        }
        (out != base).then_some(out)
    }
}

/// Converts the files of one group into another group's file. `target_base`: that file as it is
/// now (needed for a `.srm`, which also holds other things). `None` when there is nothing to carry
/// over, so the target stays as it is.
pub fn convert(from: Group, data: &[u8], to: Group, target_base: Option<&[u8]>) -> Option<Vec<u8>> {
    let save = N64Save::decode(from, data)?;
    if save.is_blank() {
        return None;
    }
    match to {
        Group::Recomp(kind) => save.to_recomp(kind).filter(|out| Some(out.as_slice()) != target_base),
        Group::Srm => save.into_srm(target_base?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 128 KB FlashRAM save with a recognisable pattern, in the N64's byte order.
    fn flash() -> Vec<u8> {
        let mut f = vec![0xFFu8; FLASH];
        for (i, b) in f.iter_mut().take(0x4000).enumerate() {
            *b = (i % 251) as u8;
        }
        f
    }

    fn empty_srm() -> Vec<u8> {
        let mut s = vec![0xFFu8; SRM_SIZE];
        // A Controller Pak with something on it, which must survive.
        for b in &mut s[EEPROM..EEPROM + 0x8000] {
            *b = 0x42;
        }
        s
    }

    #[test]
    fn groups_by_path_and_size() {
        assert_eq!(group_of("<recomp>/mm.n64.us.1.0.bin", 0x20000), Some(Group::Recomp(N64Kind::Flash)));
        assert_eq!(group_of("<recomp>/mm.n64.us.1.0.bin.bak", 0x20000), None);
        assert_eq!(group_of("<recomp>/config.json", 0x20000), None);
        assert_eq!(group_of("<retroarch>/Mupen64Plus-Next/Zelda.srm", SRM_SIZE as u64), Some(Group::Srm));
        // An SNES .srm is not an N64 one.
        assert_eq!(group_of("<retroarch>/Snes9x/Mario.srm", 0x2000), None);
    }

    #[test]
    fn recomp_to_srm_and_back_is_lossless() {
        let bin = flash();
        let srm = convert(Group::Recomp(N64Kind::Flash), &bin, Group::Srm, Some(&empty_srm())).unwrap();
        assert_eq!(srm.len(), SRM_SIZE);
        // In the .srm the words are reversed.
        assert_eq!(&srm[SRM_FLASH..SRM_FLASH + 4], &[3, 2, 1, 0]);
        // The Controller Pak is untouched.
        assert!(srm[EEPROM..EEPROM + 0x8000].iter().all(|b| *b == 0x42));
        let back = convert(Group::Srm, &srm, Group::Recomp(N64Kind::Flash), None).unwrap();
        assert_eq!(back, bin);
    }

    #[test]
    fn eeprom_and_sram_too() {
        let mut eep = vec![0u8; 0x200];
        eep[0] = 0xAB;
        eep[0x1FF] = 0xCD;
        let srm = convert(Group::Recomp(N64Kind::Eeprom4k), &eep, Group::Srm, Some(&empty_srm())).unwrap();
        // EEPROM is not swapped, and the rest of the 2 KB area stays empty.
        assert_eq!(srm[0], 0xAB);
        assert_eq!(srm[0x1FF], 0xCD);
        assert!(srm[0x200..EEPROM].iter().all(|b| *b == 0xFF));
        assert_eq!(N64Save::decode(Group::Srm, &srm).unwrap().kind(), Some(N64Kind::Eeprom4k));
        assert_eq!(convert(Group::Srm, &srm, Group::Recomp(N64Kind::Eeprom4k), None).unwrap(), eep);

        let mut sram = vec![0xFFu8; SRAM];
        sram[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let srm = convert(Group::Recomp(N64Kind::Sram), &sram, Group::Srm, Some(&empty_srm())).unwrap();
        assert_eq!(&srm[SRM_SRAM..SRM_SRAM + 8], &[4, 3, 2, 1, 8, 7, 6, 5]);
        assert_eq!(convert(Group::Srm, &srm, Group::Recomp(N64Kind::Sram), None).unwrap(), sram);
    }

    #[test]
    fn an_empty_save_never_overwrites_a_real_one() {
        // A fresh .srm from RetroArch: nothing to carry over to the recomp.
        assert_eq!(convert(Group::Srm, &empty_srm(), Group::Recomp(N64Kind::Flash), None), None);
        // A fresh recomp save (zeroes) does not blank the .srm.
        let srm = convert(Group::Recomp(N64Kind::Flash), &flash(), Group::Srm, Some(&empty_srm())).unwrap();
        assert_eq!(convert(Group::Recomp(N64Kind::Flash), &vec![0u8; FLASH], Group::Srm, Some(&srm)), None);
        // The wrong save type has nothing to give.
        assert_eq!(convert(Group::Srm, &srm, Group::Recomp(N64Kind::Sram), None), None);
        // Wrong sizes are refused, not padded.
        assert_eq!(convert(Group::Recomp(N64Kind::Flash), &[1, 2, 3], Group::Srm, Some(&srm)), None);
        assert_eq!(convert(Group::Recomp(N64Kind::Flash), &flash(), Group::Srm, Some(&[0u8; 10])), None);
    }

    #[test]
    fn nothing_changes_when_it_is_already_the_same() {
        let srm = convert(Group::Recomp(N64Kind::Flash), &flash(), Group::Srm, Some(&empty_srm())).unwrap();
        assert_eq!(convert(Group::Recomp(N64Kind::Flash), &flash(), Group::Srm, Some(&srm)), None);
        assert_eq!(convert(Group::Srm, &srm, Group::Recomp(N64Kind::Flash), Some(&flash())), None);
    }
}
