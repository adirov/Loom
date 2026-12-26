use loom_audio_payload::{
    Error, Limits, Pcm, decode_caf, decode_flac, decode_interchange, decode_movie, decode_wave,
};
use std::io::{self, BufRead, BufWriter, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut fields = line.split(' ');
        let mode = fields.next().ok_or("mode")?;
        let limits = match fields.next() {
            Some("0") => Limits::UNTRUSTED,
            Some("1") => Limits::PLUGIN,
            Some("2") => Limits::STANDARD,
            _ => return Err("limits".into()),
        };
        let hex = fields.next().ok_or("input")?;
        let mut input = Vec::with_capacity(hex.len() / 2);
        for pair in hex.as_bytes().chunks_exact(2) {
            input.push(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?);
        }
        let result = match mode {
            "p" => Pcm::parse(&input, limits).and_then(|p| p.decode()),
            "w" => decode_wave(&input, limits),
            "f" => decode_flac(&input, limits),
            "c" => decode_caf(&input, limits),
            "m" => decode_movie(&input, limits),
            "i" => decode_interchange(&input, limits),
            _ => return Err("mode".into()),
        }
        .and_then(|p| p.encode());
        match result {
            Ok(bytes) => {
                for byte in bytes {
                    write!(output, "{byte:02x}")?;
                }
            }
            Err(error) => {
                let name = match error {
                    Error::Truncated => "truncated",
                    Error::BadMagic => "badMagic",
                    Error::UnsupportedVersion => "unsupportedVersion",
                    Error::BadFormat => "badFormat",
                    Error::LimitExceeded => "limitExceeded",
                    Error::BadSamples => "badSamples",
                    Error::TrailingBytes => "trailingBytes",
                };
                write!(output, "!{name}")?;
            }
        }
        writeln!(output)?;
    }
    Ok(())
}
