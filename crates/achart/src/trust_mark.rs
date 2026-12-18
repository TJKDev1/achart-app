//! Persistent storage and first-start setup for the user's trust mark (VISION §3, #31).
//!
//! The mark lives in `trust-mark.toml` inside the data folder beside `preferences.toml`, outside
//! every workspace and plugin store so no plugin can read or modify it. On startup the app reads
//! the file and gives the mark to the host, which draws it on every trust screen; on first start
//! (or when the file can't be read), [`setup::TrustMarkSetup`] asks the user to pick one and
//! confirm.

pub(crate) mod setup;

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use achart_desktop::TrustMark;
use achart_draw::Color;

/// File name of the saved trust mark inside the user's data folder.
pub(crate) const FILE_NAME: &str = "trust-mark.toml";

/// Current format version written to `trust-mark.toml`.
const FORMAT_VERSION: u32 = 1;

/// Maximum bytes read from `trust-mark.toml` (a valid file is under 200 bytes).
const MAX_FILE_BYTES: u64 = 4096;

/// Error message for malformed `#RRGGBB` strings in `trust-mark.toml`.
const HEX_ERROR: &str = "colour must be `#RRGGBB` (six hex digits)";

/// Path to `trust-mark.toml` inside the user's data folder `data`.
#[must_use]
pub(crate) fn path_in(data: &Path) -> PathBuf {
    data.join(FILE_NAME)
}

/// Loads the trust mark from `path`, returning `Ok(None)` when the file doesn't exist yet.
///
/// # Errors
///
/// If the file exceeds [`MAX_FILE_BYTES`], can't be read, isn't valid UTF-8, or fails validation.
pub(crate) fn load(path: &Path) -> Result<Option<TrustMark>, String> {
    let read_err =
        |error: io::Error| format!("couldn't read trust mark in {}: {error}", path.display());
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(read_err(error)),
    };
    let mut bytes = Vec::new();
    // Read one byte past the limit so an oversized file is detected without reading it whole.
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(read_err)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!(
            "trust mark file {} is larger than {MAX_FILE_BYTES} bytes",
            path.display()
        ));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_not_utf8| format!("trust mark file {} isn't valid UTF-8", path.display()))?;
    parse_toml(&text)
        .map(Some)
        .map_err(|error| format!("couldn't parse trust mark in {}: {error}", path.display()))
}

/// Saves `mark` to `path` via a synced temporary file beside it and an atomic rename.
///
/// # Errors
///
/// If the parent folder can't be created or the temporary file can't be written, synced or
/// renamed over `path`.
pub(crate) fn save(path: &Path, mark: &TrustMark) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let partial = partial_of(path);
    let bytes = encode_toml(mark);
    let written =
        write_synced(&partial, bytes.as_bytes()).and_then(|()| fs::rename(&partial, path));
    if written.is_err() {
        let _ignored = fs::remove_file(&partial);
    }
    written
}

/// Encodes `mark` as a minimal TOML document at [`FORMAT_VERSION`].
#[must_use]
pub(crate) fn encode_toml(mark: &TrustMark) -> String {
    let symbol = escape_toml_string(mark.symbol());
    let color = format_hex_color(mark.color());
    format!(
        "# Your trust mark: shown on every host screen so a plugin can't forge one.\n\
         version = {FORMAT_VERSION}\n\
         symbol = \"{symbol}\"\n\
         color = \"{color}\"\n"
    )
}

/// Parses a `trust-mark.toml` document into a validated [`TrustMark`].
///
/// # Errors
///
/// If syntax is invalid, the version isn't [`FORMAT_VERSION`], a key is unknown, repeated or
/// missing, or the colour/symbol fails [`TrustMark::new`].
pub(crate) fn parse_toml(text: &str) -> Result<TrustMark, String> {
    let mut has_version = false;
    let mut symbol: Option<String> = None;
    let mut color: Option<Color> = None;
    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        parse_line(line, &mut has_version, &mut symbol, &mut color)
            .map_err(|error| format!("line {line_no}: {error}"))?;
    }
    if !has_version {
        return Err("missing `version`".into());
    }
    let symbol = symbol.ok_or_else(|| "missing `symbol`".to_owned())?;
    let color = color.ok_or_else(|| "missing `color`".to_owned())?;
    TrustMark::new(symbol, color).map_err(|error| error.to_string())
}

fn parse_line(
    line: &str,
    has_version: &mut bool,
    symbol: &mut Option<String>,
    color: &mut Option<Color>,
) -> Result<(), String> {
    let Some((raw_key, raw_value)) = line.split_once('=') else {
        return Err("expected `key = value`".into());
    };
    let key = raw_key.trim();
    let value = raw_value.trim();
    match key {
        "version" => parse_version(value, has_version),
        "symbol" => {
            let parsed =
                unescape_toml_string(value).map_err(|e| format!("invalid `symbol`: {e}"))?;
            set_once(symbol, "symbol", parsed)
        }
        "color" => {
            let text = unescape_toml_string(value).map_err(|e| format!("invalid `color`: {e}"))?;
            let parsed = parse_hex_color(&text)?;
            set_once(color, "color", parsed)
        }
        other => Err(format!("unknown key `{other}`")),
    }
}

/// Formats an opaque sRGB colour as `#RRGGBB`.
#[must_use]
pub(crate) fn format_hex_color(color: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
}

/// Parses an opaque `#RRGGBB` sRGB hex colour (ignoring surrounding spaces).
///
/// # Errors
///
/// If `input` isn't `#` followed by six hexadecimal digits.
pub(crate) fn parse_hex_color(input: &str) -> Result<Color, String> {
    let trimmed = input.trim();
    let Some(hex) = trimmed.strip_prefix('#') else {
        return Err("colour must start with `#` (for example `#0B7285`)".into());
    };
    if hex.len() != 6 || !hex.is_ascii() {
        return Err(HEX_ERROR.into());
    }
    let r = parse_hex_byte(hex.get(0..2))?;
    let g = parse_hex_byte(hex.get(2..4))?;
    let b = parse_hex_byte(hex.get(4..6))?;
    Ok(Color::rgb(r, g, b))
}

fn parse_hex_byte(digits: Option<&str>) -> Result<u8, String> {
    let digits = digits.ok_or_else(|| HEX_ERROR.to_owned())?;
    u8::from_str_radix(digits, 16).map_err(|_bad| HEX_ERROR.to_owned())
}

fn parse_version(value: &str, seen: &mut bool) -> Result<(), String> {
    if *seen {
        return Err("duplicate `version`".into());
    }
    let parsed: u32 = value
        .parse()
        .map_err(|_bad| format!("invalid `version` `{value}`"))?;
    if parsed != FORMAT_VERSION {
        return Err(format!("unsupported trust mark version {parsed}"));
    }
    *seen = true;
    Ok(())
}

fn set_once<T>(slot: &mut Option<T>, key: &str, value: T) -> Result<(), String> {
    if slot.replace(value).is_some() {
        return Err(format!("duplicate `{key}`"));
    }
    Ok(())
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (byte_index, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return line.get(..byte_index).unwrap_or(line),
            _ => {}
        }
    }
    line
}

/// Escapes `\` and `"` for a TOML basic string. `TrustMark::new` already rejects control
/// characters, so no other characters need escaping.
fn escape_toml_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out
}

/// Unescapes a TOML basic string. Accepts `\uXXXX` and `\UXXXXXXXX` in addition to `\\` and `\"`
/// so hand-edited `trust-mark.toml` files using Unicode escapes still load cleanly.
fn unescape_toml_string(raw: &str) -> Result<String, String> {
    let inner = raw
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .ok_or_else(|| "expected a quoted string".to_owned())?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            if ch == '"' {
                return Err("unescaped quote inside string".into());
            }
            out.push(ch);
            continue;
        }
        let Some(esc) = chars.next() else {
            return Err("trailing backslash".into());
        };
        match esc {
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            'u' => out.push(read_unicode_escape(&mut chars, 4)?),
            'U' => out.push(read_unicode_escape(&mut chars, 8)?),
            other => return Err(format!("unsupported escape `\\{other}`")),
        }
    }
    Ok(out)
}

fn read_unicode_escape(chars: &mut std::str::Chars<'_>, digits: usize) -> Result<char, String> {
    let mut hex = String::with_capacity(digits);
    for _ in 0..digits {
        let Some(ch) = chars.next() else {
            return Err("truncated unicode escape".into());
        };
        hex.push(ch);
    }
    let code =
        u32::from_str_radix(&hex, 16).map_err(|_bad| format!("invalid unicode escape `{hex}`"))?;
    char::from_u32(code).ok_or_else(|| format!("invalid unicode scalar `U+{code:04X}`"))
}

fn partial_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".partial");
    PathBuf::from(name)
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests;
