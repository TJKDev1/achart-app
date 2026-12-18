//! Parser for `plugins/schema-lint.toml`, a minimal TOML subset with no extra dependencies.
//!
//! Each section header names one plugin id (such as `["chart.candles"]`), and holds string lists
//! under `unitless` and `primary_style`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Per-plugin lint exceptions read from `schema-lint.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PluginExceptions {
    /// Numeric fields that genuinely have no unit (such as a ratio or RSI level).
    pub(crate) unitless: BTreeSet<String>,
    /// Style fields allowed to carry `Importance::Primary` (such as a line's colour).
    pub(crate) primary_style: BTreeSet<String>,
}

/// Parsed contents of `schema-lint.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LintConfig {
    plugins: BTreeMap<String, PluginExceptions>,
}

/// Why a line of `schema-lint.toml` failed to parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfigError {
    /// 1-based line number.
    pub(crate) line: usize,
    /// Human-readable description.
    pub(crate) message: String,
}

impl ConfigError {
    fn at(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// One section being parsed, tracking which keys appeared so repeated empty lists fail too.
struct Section {
    id: String,
    line: usize,
    exceptions: PluginExceptions,
    seen_unitless: bool,
    seen_primary_style: bool,
}

impl Section {
    fn new(id: String, line: usize) -> Self {
        Self {
            id,
            line,
            exceptions: PluginExceptions::default(),
            seen_unitless: false,
            seen_primary_style: false,
        }
    }

    /// Applies `key = items`, rejecting unknown or repeated keys and duplicate field names.
    fn apply(&mut self, key: &str, items: Vec<String>, line: usize) -> Result<(), ConfigError> {
        let (target, seen) = match key {
            "unitless" => (&mut self.exceptions.unitless, &mut self.seen_unitless),
            "primary_style" => (
                &mut self.exceptions.primary_style,
                &mut self.seen_primary_style,
            ),
            other => {
                return Err(ConfigError::at(
                    line,
                    format!("unknown key `{other}` (expected `unitless` or `primary_style`)"),
                ));
            }
        };
        if *seen {
            return Err(ConfigError::at(line, format!("duplicate key `{key}`")));
        }
        *seen = true;
        for item in items {
            if !target.insert(item.clone()) {
                return Err(ConfigError::at(
                    line,
                    format!("duplicate field `{item}` in `{key}`"),
                ));
            }
        }
        Ok(())
    }
}

impl LintConfig {
    /// Parses `text` as a `schema-lint.toml` file.
    pub(crate) fn parse(text: &str) -> Result<Self, ConfigError> {
        let mut sections: Vec<Section> = Vec::new();
        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            let content = strip_comment(raw).trim();
            if content.is_empty() {
                continue;
            }
            if content.starts_with('[') {
                let id = parse_section(content, line)?;
                sections.push(Section::new(id, line));
                continue;
            }
            let Some(current) = sections.last_mut() else {
                return Err(ConfigError::at(
                    line,
                    "setting appears before any plugin section",
                ));
            };
            let (key, items) = parse_list_assignment(content, line)?;
            current.apply(key, items, line)?;
        }
        let mut plugins = BTreeMap::new();
        for section in sections {
            if plugins.contains_key(&section.id) {
                return Err(ConfigError::at(
                    section.line,
                    format!("duplicate section [{}]", section.id),
                ));
            }
            plugins.insert(section.id, section.exceptions);
        }
        Ok(Self { plugins })
    }

    /// Returns the exceptions declared for `plugin`, if any.
    pub(crate) fn exceptions_for(&self, plugin: &str) -> Option<&PluginExceptions> {
        self.plugins.get(plugin)
    }

    /// Returns every plugin id declared in the config, in sorted order.
    pub(crate) fn plugins(&self) -> impl Iterator<Item = &str> {
        self.plugins.keys().map(String::as_str)
    }
}

/// Parses `[id]` or `["id"]` into a non-empty plugin id.
fn parse_section(content: &str, line: usize) -> Result<String, ConfigError> {
    let inner = content
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .map(str::trim)
        .ok_or_else(|| ConfigError::at(line, "section header must end with `]`"))?;
    let name = if inner.starts_with('"') {
        parse_quoted(inner, line)?
    } else {
        inner.to_owned()
    };
    if name.is_empty() {
        return Err(ConfigError::at(line, "empty plugin id in section header"));
    }
    Ok(name)
}

/// Parses `key = ["a", "b"]` on a single line, allowing an optional trailing comma.
fn parse_list_assignment(content: &str, line: usize) -> Result<(&str, Vec<String>), ConfigError> {
    let (key, value) = content
        .split_once('=')
        .ok_or_else(|| ConfigError::at(line, "expected `key = [\"field\", ...]`"))?;
    let key = key.trim();
    let inner = value
        .trim()
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .map(str::trim)
        .ok_or_else(|| {
            ConfigError::at(
                line,
                format!("value for `{key}` must be a bracketed string list"),
            )
        })?;
    if inner.is_empty() {
        return Ok((key, Vec::new()));
    }
    // Strip at most one trailing comma; any other empty entry (`[,]`, `["a",, "b"]`) fails below.
    let entries = inner.strip_suffix(',').unwrap_or(inner);
    let mut items = Vec::new();
    for raw in entries.split(',') {
        let item = parse_quoted(raw.trim(), line)?;
        if item.is_empty() {
            return Err(ConfigError::at(
                line,
                format!("empty field name in `{key}`"),
            ));
        }
        items.push(item);
    }
    Ok((key, items))
}

/// Parses a double-quoted TOML string without escape sequences.
fn parse_quoted(text: &str, line: usize) -> Result<String, ConfigError> {
    let inner = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .ok_or_else(|| {
            ConfigError::at(
                line,
                format!("expected a double-quoted string, found `{text}`"),
            )
        })?;
    if inner.contains('"') || inner.contains('\\') {
        return Err(ConfigError::at(
            line,
            format!("unexpected quote or backslash inside `{text}`"),
        ));
    }
    Ok(inner.to_owned())
}

/// Strips a trailing `# ...` comment outside double-quoted strings.
fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (index, ch) in line.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == '#' && !in_quotes {
            return line.get(..index).unwrap_or(line);
        }
    }
    line
}
