#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Wav,
    Caf,
    M4a,
    Aac,
}

impl Container {
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_lowercase().as_str() {
            "wav" => Some(Self::Wav),
            "caf" => Some(Self::Caf),
            "m4a" => Some(Self::M4a),
            "aac" => Some(Self::Aac),
            _ => None,
        }
    }

    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        let b = bytes.first_chunk::<12>()?;
        if &b[..4] == b"RIFF" && &b[8..12] == b"WAVE" {
            return Some(Self::Wav);
        }
        if &b[..6] == b"caff\x00\x01" {
            return Some(Self::Caf);
        }
        if &b[4..8] == b"ftyp" {
            return matches!(
                &b[8..12],
                b"M4A " | b"M4B " | b"mp42" | b"mp41" | b"isom" | b"iso2" | b"dash" | b"M4V "
            )
            .then_some(Self::M4a);
        }
        if b[0] == 255 && b[1] & 0xf6 == 0xf0 && ((b[2] >> 2) & 15) < 13 {
            return Some(Self::Aac);
        }
        None
    }

    pub fn matches_extension(bytes: &[u8], extension: &str) -> bool {
        Self::from_extension(extension).is_some_and(|declared| {
            Self::sniff(bytes) == Some(declared) && !Self::looks_executable(bytes)
        })
    }

    pub fn looks_executable(bytes: &[u8]) -> bool {
        let Some(word) = bytes.first_chunk::<4>() else {
            return false;
        };
        bytes.starts_with(b"#!")
            || matches!(
                u32::from_be_bytes(*word),
                0xfeedface
                    | 0xfeedfacf
                    | 0xcefaedfe
                    | 0xcffaedfe
                    | 0xcafebabe
                    | 0xbebafeca
                    | 0x7f454c46
                    | 0x4c4f4f4d
                    | 0x4d544c42
            )
    }
}
