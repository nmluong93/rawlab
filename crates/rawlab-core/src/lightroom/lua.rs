//! A small reader for the Lua tables Lightroom writes: `.lrtemplate` presets and the Develop
//! settings text of a catalog (`s = { Exposure2012 = 0.5, ... }`).
//!
//! It reads table constructors, strings, numbers and booleans, and runs no code.

use super::settings::{LrSettings, LrValue, MAX_CURVE_POINTS};

/// A Lua value.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Lua {
    Nil,
    Bool(bool),
    Number(f64),
    Str(String),
    Table(LuaTable),
}

/// A table: named fields (`key = value`) and positional items, each in file order.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct LuaTable {
    pub fields: Vec<(String, Lua)>,
    pub items: Vec<Lua>,
}

impl LuaTable {
    pub fn get(&self, key: &str) -> Option<&Lua> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn table(&self, key: &str) -> Option<&LuaTable> {
        match self.get(key)? {
            Lua::Table(t) => Some(t),
            _ => None,
        }
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Lua::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The fields as Develop settings: numbers and booleans as numbers, strings as text, a
    /// flat list of numbers as a point curve (`{ x1, y1, x2, y2, ... }`), other tables as
    /// [`LrValue::Nested`].
    pub fn to_settings(&self) -> LrSettings {
        let mut s = LrSettings::default();
        for (k, v) in &self.fields {
            let value = match v {
                Lua::Nil => continue,
                Lua::Bool(b) => LrValue::Number(f64::from(u8::from(*b))),
                Lua::Number(n) => LrValue::Number(*n),
                Lua::Str(t) => LrValue::Text(t.clone()),
                Lua::Table(t) => t.points().map_or(LrValue::Nested, LrValue::Points),
            };
            s.insert(k.clone(), value);
        }
        s
    }

    fn points(&self) -> Option<Vec<[f32; 2]>> {
        let n = self.items.len();
        if !self.fields.is_empty() || n == 0 || !n.is_multiple_of(2) || n > 2 * MAX_CURVE_POINTS {
            return None;
        }
        let nums: Option<Vec<f32>> = self
            .items
            .iter()
            .map(|v| match v {
                Lua::Number(n) => Some(*n as f32).filter(|v| v.is_finite()),
                _ => None,
            })
            .collect();
        Some(nums?.chunks(2).map(|p| [p[0], p[1]]).collect())
    }
}

/// Deepest table nesting read, so a hostile file cannot exhaust the stack.
const MAX_DEPTH: usize = 64;

/// Parse `name = value` or a bare value, with nothing after it but space and comments.
pub(super) fn parse(src: &str) -> Result<Lua, String> {
    let mut p = Parser {
        s: src.as_bytes(),
        i: 0,
    };
    p.skip_space()?;
    let start = p.i;
    if p.ident().is_some() {
        p.skip_space()?;
        if !p.eat(b'=') {
            p.i = start;
        }
    }
    let v = p.value(0)?;
    p.skip_space()?;
    if p.i != p.s.len() {
        return Err(format!("unexpected text at byte {}", p.i));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        let hit = self.peek() == Some(c);
        if hit {
            self.i += 1;
        }
        hit
    }

    fn skip_space(&mut self) -> Result<(), String> {
        loop {
            while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"--") {
                self.i += 2;
                if let Some(level) = self.long_bracket_level() {
                    self.long_string(level).map_err(|_| "unclosed comment")?;
                } else {
                    while self.peek().is_some_and(|c| c != b'\n') {
                        self.i += 1;
                    }
                }
            } else {
                return Ok(());
            }
        }
    }

    fn ident(&mut self) -> Option<String> {
        let start = self.i;
        if !self.peek().is_some_and(|c| c.is_ascii_alphabetic() || c == b'_') {
            return None;
        }
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            self.i += 1;
        }
        Some(String::from_utf8_lossy(&self.s[start..self.i]).into_owned())
    }

    fn value(&mut self, depth: usize) -> Result<Lua, String> {
        self.skip_space()?;
        match self.peek() {
            Some(b'{') => self.table(depth + 1),
            Some(b'"' | b'\'') => self.quoted().map(Lua::Str),
            Some(b'[') => {
                let level = self.long_bracket_level().ok_or("bad [")?;
                self.long_string(level).map(Lua::Str)
            }
            Some(c) if c == b'-' || c == b'.' || c.is_ascii_digit() => self.number().map(Lua::Number),
            Some(_) => match self.ident().as_deref() {
                Some("true") => Ok(Lua::Bool(true)),
                Some("false") => Ok(Lua::Bool(false)),
                Some("nil") => Ok(Lua::Nil),
                _ => Err(format!("unexpected value at byte {}", self.i)),
            },
            None => Err("unexpected end".into()),
        }
    }

    fn table(&mut self, depth: usize) -> Result<Lua, String> {
        if depth > MAX_DEPTH {
            return Err("tables nested too deeply".into());
        }
        self.i += 1; // '{'
        let mut t = LuaTable::default();
        loop {
            self.skip_space()?;
            if self.eat(b'}') {
                return Ok(Lua::Table(t));
            }
            let start = self.i;
            let key = if self.peek() == Some(b'[') && self.long_bracket_level().is_none() {
                self.i += 1;
                let k = match self.value(depth)? {
                    Lua::Str(s) => s,
                    Lua::Number(n) => n.to_string(),
                    _ => return Err("bad table key".into()),
                };
                self.skip_space()?;
                if !self.eat(b']') {
                    return Err("missing ]".into());
                }
                self.skip_space()?;
                if !self.eat(b'=') {
                    return Err("missing =".into());
                }
                Some(k)
            } else if let Some(k) = self.ident() {
                self.skip_space()?;
                if self.eat(b'=') {
                    Some(k)
                } else {
                    self.i = start;
                    None
                }
            } else {
                None
            };
            let v = self.value(depth)?;
            match key {
                Some(k) => t.fields.push((k, v)),
                None => t.items.push(v),
            }
            self.skip_space()?;
            if !self.eat(b',') && !self.eat(b';') {
                self.skip_space()?;
                if !self.eat(b'}') {
                    return Err(format!("expected , or }} at byte {}", self.i));
                }
                return Ok(Lua::Table(t));
            }
        }
    }

    fn number(&mut self) -> Result<f64, String> {
        let start = self.i;
        self.eat(b'-');
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E'))
        {
            self.i += 1;
            if matches!(self.s[self.i - 1], b'e' | b'E') && matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
        }
        let text = std::str::from_utf8(&self.s[start..self.i]).map_err(|e| e.to_string())?;
        text.parse().map_err(|_| format!("bad number {text}"))
    }

    fn quoted(&mut self) -> Result<String, String> {
        let quote = self.s[self.i];
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = self.peek().ok_or("unclosed string")?;
            self.i += 1;
            match c {
                c if c == quote => return Ok(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => {
                    let e = self.peek().ok_or("unclosed string")?;
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'0'..=b'9' => {
                            let start = self.i - 1;
                            while self.i < start + 3 && self.peek().is_some_and(|c| c.is_ascii_digit()) {
                                self.i += 1;
                            }
                            let code: u32 = std::str::from_utf8(&self.s[start..self.i])
                                .ok()
                                .and_then(|d| d.parse().ok())
                                .ok_or("bad escape")?;
                            out.push(u8::try_from(code).map_err(|_| "bad escape")?);
                        }
                        other => out.push(other),
                    }
                }
                c => out.push(c),
            }
        }
    }

    /// At `[` followed by `=`* and `[`: the number of `=`. Does not move.
    fn long_bracket_level(&self) -> Option<usize> {
        let rest = &self.s[self.i..];
        if rest.first() != Some(&b'[') {
            return None;
        }
        let level = rest[1..].iter().take_while(|c| **c == b'=').count();
        (rest.get(1 + level) == Some(&b'[')).then_some(level)
    }

    fn long_string(&mut self, level: usize) -> Result<String, String> {
        self.i += level + 2;
        let close: Vec<u8> = [b"]".as_slice(), &vec![b'='; level], b"]"].concat();
        // A newline right after the opening bracket is not part of the string.
        if self.peek() == Some(b'\n') {
            self.i += 1;
        }
        let rest = &self.s[self.i..];
        let end = rest
            .windows(close.len())
            .position(|w| w == close.as_slice())
            .ok_or("unclosed long string")?;
        let text = String::from_utf8_lossy(&rest[..end]).into_owned();
        self.i += end + close.len();
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATE: &str = r#"s = {
	id = "6A5C5E9C-1234",
	internalName = "Moody",
	title = "$$$/Presets/Moody=Moody",
	type = "Develop",
	value = {
		settings = {
			Exposure2012 = -0.35,
			Contrast2012 = 18,
			ConvertToGrayscale = false,
			EnableGrayscaleMix = true,
			ToneCurvePV2012 = {
				0,
				12,
				255,
				250,
			},
			WhiteBalance = "As Shot",
			-- a comment
			RetouchInfo = { },
			["Odd Key"] = 'it\'s',
		},
		uuid = "1D4C",
	},
	version = 0,
}
"#;

    #[test]
    fn reads_a_develop_preset_template() {
        let Lua::Table(t) = parse(TEMPLATE).unwrap() else {
            panic!("not a table")
        };
        assert_eq!(t.str("type"), Some("Develop"));
        assert_eq!(t.str("title"), Some("$$$/Presets/Moody=Moody"));
        let s = t.table("value").unwrap().table("settings").unwrap().to_settings();
        assert_eq!(s.number("Exposure2012"), Some(-0.35));
        assert_eq!(s.number("Contrast2012"), Some(18.0));
        assert_eq!(s.number("ConvertToGrayscale"), Some(0.0));
        assert_eq!(s.number("EnableGrayscaleMix"), Some(1.0));
        assert_eq!(
            s.get("ToneCurvePV2012"),
            Some(&LrValue::Points(vec![[0.0, 12.0], [255.0, 250.0]]))
        );
        assert_eq!(s.text("WhiteBalance"), Some("As Shot"));
        assert_eq!(s.get("RetouchInfo"), Some(&LrValue::Nested));
        assert_eq!(s.text("Odd Key"), Some("it's"));
    }

    #[test]
    fn curves_with_bad_or_too_many_points_are_not_read_as_curves() {
        let many = format!("s = {{ C = {{ {} }} }}", "1, ".repeat(2 * MAX_CURVE_POINTS + 2));
        for src in [
            "s = { C = { 0, 1e999, 255, 255 } }",
            "s = { C = { 0, 1, 2 } }",
            many.as_str(),
        ] {
            let Lua::Table(t) = parse(src).unwrap() else {
                panic!()
            };
            assert_eq!(t.to_settings().get("C"), Some(&LrValue::Nested), "{src}");
        }
    }

    #[test]
    fn reads_values_lightroom_writes() {
        assert_eq!(parse("1.5e-3").unwrap(), Lua::Number(0.0015));
        assert_eq!(parse("-2").unwrap(), Lua::Number(-2.0));
        assert_eq!(parse("nil").unwrap(), Lua::Nil);
        assert_eq!(parse("\"a\\\"b\\65\"").unwrap(), Lua::Str("a\"bA".into()));
        assert_eq!(parse("[==[\nx]]y]==]").unwrap(), Lua::Str("x]]y".into()));
        assert_eq!(
            parse("--[[ long\ncomment ]] { 1; 2 }").unwrap(),
            Lua::Table(LuaTable {
                fields: vec![],
                items: vec![Lua::Number(1.0), Lua::Number(2.0)],
            })
        );
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        let deep = "{".repeat(MAX_DEPTH + 5);
        for bad in [
            "s = {",
            "s = { a = }",
            "{ 1 2 }",
            "\"open",
            "--[[ s = { Exposure2012 = 1 }",
            "[[open",
            "{ [true] = 1 }",
            "1 2",
            "",
            "s =",
            deep.as_str(),
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
