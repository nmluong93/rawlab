//! A small XML reader for Lightroom `.xmp` presets: the `crs:` (Camera Raw) settings of the
//! top-level `rdf:Description` elements, as attributes or child elements.
//!
//! It reads only what XMP presets use (elements, attributes, text, entities, comments) and
//! is not a general XML parser. Nested structures (local adjustments, a profile look) are
//! recorded as [`LrValue::Nested`] so they can be reported, never read as top-level settings.

use super::settings::{LrSettings, LrValue, MAX_CURVE_POINTS};

/// The Camera Raw namespace prefix Lightroom writes.
const CRS: &str = "crs:";

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Open {
        name: String,
        attrs: Vec<(String, String)>,
        empty: bool,
    },
    Close(String),
    Text(String),
}

/// The settings found in an XMP document, and its preset name (`crs:Name`) if it has one.
#[derive(Debug, Default)]
pub(super) struct XmpPreset {
    pub settings: LrSettings,
    pub name: Option<String>,
}

pub(super) fn read_xmp(src: &str) -> Result<XmpPreset, String> {
    let tokens = tokenize(src)?;
    let mut out = XmpPreset::default();
    // Names of the open elements.
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            Token::Open { name, attrs, empty } => {
                let top_description =
                    name == "rdf:Description" && stack.last().is_some_and(|p| p == "rdf:RDF");
                if top_description {
                    for (k, v) in attrs {
                        if let Some(key) = k.strip_prefix(CRS) {
                            out.settings.insert(key, LrValue::Text(v.clone()));
                        }
                    }
                    if !empty {
                        i = read_description_children(&tokens, i + 1, &mut out)?;
                        continue;
                    }
                } else if !empty {
                    stack.push(name.clone());
                }
            }
            Token::Close(name) => {
                if stack.pop().as_deref() != Some(name) {
                    return Err(format!("unexpected </{name}>"));
                }
            }
            Token::Text(_) => {}
        }
        i += 1;
    }
    if let Some(LrValue::Text(name)) = out.settings.get("Name") {
        out.name = Some(name.clone());
    }
    Ok(out)
}

/// Read the children of a top-level `rdf:Description` starting at `start`; returns the index
/// after its closing tag.
fn read_description_children(tokens: &[Token], start: usize, out: &mut XmpPreset) -> Result<usize, String> {
    let mut i = start;
    loop {
        match tokens.get(i) {
            None => return Err("unclosed rdf:Description".into()),
            Some(Token::Close(name)) if name == "rdf:Description" => return Ok(i + 1),
            Some(Token::Close(name)) => return Err(format!("unexpected </{name}>")),
            Some(Token::Text(_)) => i += 1,
            Some(Token::Open { name, empty, .. }) => {
                let end = if *empty { i + 1 } else { element_end(tokens, i)? };
                if let Some(key) = name.strip_prefix(CRS) {
                    let inner = if *empty {
                        &tokens[0..0]
                    } else {
                        &tokens[i + 1..end - 1]
                    };
                    out.settings.insert(key, element_value(inner));
                }
                i = end;
            }
        }
    }
}

/// Index just after the element opened at `open` is closed.
fn element_end(tokens: &[Token], open: usize) -> Result<usize, String> {
    let mut depth = 0usize;
    for (j, t) in tokens.iter().enumerate().skip(open) {
        match t {
            Token::Open { empty: false, .. } => depth += 1,
            Token::Close(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(j + 1);
                }
            }
            _ => {}
        }
    }
    Err("unclosed element".into())
}

/// The value of a `crs:` child element from the tokens inside it: plain text, the first item
/// of an `rdf:Alt` (a localized name), a point curve from an `rdf:Seq` of `"x, y"` items, or
/// [`LrValue::Nested`] for anything else.
fn element_value(inner: &[Token]) -> LrValue {
    let opens: Vec<&str> = inner
        .iter()
        .filter_map(|t| match t {
            Token::Open { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let texts = || {
        inner.iter().filter_map(|t| match t {
            Token::Text(s) => Some(s.as_str()),
            _ => None,
        })
    };
    match opens.first() {
        None => LrValue::Text(texts().collect::<String>()),
        Some(&"rdf:Alt") if opens[1..].iter().all(|n| *n == "rdf:li") => {
            LrValue::Text(texts().next().unwrap_or_default().to_string())
        }
        Some(&"rdf:Seq") if opens[1..].iter().all(|n| *n == "rdf:li") => {
            let points: Option<Vec<[f32; 2]>> = texts().map(parse_point).collect();
            points
                .filter(|p| p.len() <= MAX_CURVE_POINTS)
                .map_or(LrValue::Nested, LrValue::Points)
        }
        Some(_) => LrValue::Nested,
    }
}

/// `"x, y"` with both finite (Rust also parses `NaN` and `inf`).
fn parse_point(s: &str) -> Option<[f32; 2]> {
    let (x, y) = s.split_once(',')?;
    let p: [f32; 2] = [x.trim().parse().ok()?, y.trim().parse().ok()?];
    p.iter().all(|v| v.is_finite()).then_some(p)
}

fn tokenize(src: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut rest = src;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = skip_past(after, "-->")?;
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let end = after.find("]]>").ok_or("unclosed CDATA")?;
            out.push(Token::Text(after[..end].to_string()));
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("<?") {
            rest = skip_past(after, "?>")?;
        } else if let Some(after) = rest.strip_prefix("<!") {
            rest = skip_past(after, ">")?;
        } else if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>').ok_or("unclosed tag")?;
            out.push(Token::Close(after[..end].trim().to_string()));
            rest = &after[end + 1..];
        } else if let Some(after) = rest.strip_prefix('<') {
            let (token, after) = open_tag(after)?;
            out.push(token);
            rest = after;
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = decode_entities(&rest[..end]);
            if !text.trim().is_empty() {
                out.push(Token::Text(text.trim().to_string()));
            }
            rest = &rest[end..];
        }
    }
    Ok(out)
}

fn skip_past<'a>(s: &'a str, end: &str) -> Result<&'a str, String> {
    s.find(end)
        .map(|i| &s[i + end.len()..])
        .ok_or_else(|| format!("missing {end}"))
}

/// Parse an opening tag after its `<`; returns the token and the text after the tag.
fn open_tag(s: &str) -> Result<(Token, &str), String> {
    let name_end = s
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .ok_or("unclosed tag")?;
    let name = s[..name_end].to_string();
    if name.is_empty() {
        return Err("empty tag name".into());
    }
    let mut rest = &s[name_end..];
    let mut attrs = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("/>") {
            return Ok((
                Token::Open {
                    name,
                    attrs,
                    empty: true,
                },
                after,
            ));
        }
        if let Some(after) = rest.strip_prefix('>') {
            return Ok((
                Token::Open {
                    name,
                    attrs,
                    empty: false,
                },
                after,
            ));
        }
        let eq = rest
            .find('=')
            .ok_or_else(|| format!("bad attribute in <{name}>"))?;
        let key = rest[..eq].trim().to_string();
        let after_eq = rest[eq + 1..].trim_start();
        let quote = after_eq
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'')
            .ok_or_else(|| format!("unquoted attribute {key}"))?;
        let body = &after_eq[1..];
        let end = body
            .find(quote)
            .ok_or_else(|| format!("unclosed attribute {key}"))?;
        attrs.push((key, decode_entities(&body[..end])));
        rest = &body[end + 1..];
    }
}

/// Longest entity name read, `#x10FFFF` with room to spare.
const MAX_ENTITY: usize = 10;

/// Replace the XML entities (`&amp;`, `&#10;`, ...) in `s`. An unknown one is kept as is. Each
/// `&` looks only a few bytes ahead for its `;`, so the time stays linear in the length.
pub(crate) fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after.bytes().take(MAX_ENTITY + 1).position(|b| b == b';');
        let decoded = semi.and_then(|semi| {
            let entity = &after[..semi];
            let c = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity
                    .strip_prefix("#x")
                    .map(|h| u32::from_str_radix(h, 16).ok())
                    .unwrap_or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((c, semi))
        });
        match decoded {
            Some((c, semi)) => {
                out.push(c);
                rest = &after[semi + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRESET: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <!-- a comment with <tags> -->
  <rdf:Description rdf:about=""
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    crs:PresetType="Normal"
    crs:Exposure2012="+0.50"
    crs:Shadows2012="+35"
    crs:WhiteBalance="As Shot"
    crs:Copyright="Tom &amp; Jerry">
   <crs:Name>
    <rdf:Alt>
     <rdf:li xml:lang="x-default">Warm &amp; Soft</rdf:li>
    </rdf:Alt>
   </crs:Name>
   <crs:Clarity2012>-10</crs:Clarity2012>
   <crs:ToneCurvePV2012>
    <rdf:Seq>
     <rdf:li>0, 20</rdf:li>
     <rdf:li>255, 245</rdf:li>
    </rdf:Seq>
   </crs:ToneCurvePV2012>
   <crs:Look>
    <rdf:Description crs:Name="Adobe Color" crs:Amount="1">
     <crs:Parameters>
      <rdf:Description crs:Exposure2012="+3.00"/>
     </crs:Parameters>
    </rdf:Description>
   </crs:Look>
   <crs:Empty/>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#;

    #[test]
    fn reads_attributes_elements_names_and_curves() {
        let x = read_xmp(PRESET).unwrap();
        let s = &x.settings;
        assert_eq!(x.name.as_deref(), Some("Warm & Soft"));
        assert_eq!(s.number("Exposure2012"), Some(0.5));
        assert_eq!(s.number("Shadows2012"), Some(35.0));
        assert_eq!(s.number("Clarity2012"), Some(-10.0));
        assert_eq!(s.text("WhiteBalance"), Some("As Shot"));
        assert_eq!(s.text("Copyright"), Some("Tom & Jerry"));
        assert_eq!(
            s.get("ToneCurvePV2012"),
            Some(&LrValue::Points(vec![[0.0, 20.0], [255.0, 245.0]]))
        );
        assert_eq!(s.text("Empty"), Some(""));
    }

    #[test]
    fn nested_settings_are_markers_not_top_level_values() {
        let s = read_xmp(PRESET).unwrap().settings;
        assert_eq!(s.get("Look"), Some(&LrValue::Nested));
        // The look's own Exposure2012 (+3) must not replace the preset's (+0.5).
        assert_eq!(s.number("Exposure2012"), Some(0.5));
        assert_eq!(s.get("Amount"), None);
    }

    #[test]
    fn every_top_level_description_is_read() {
        let src = r#"<x:xmpmeta><rdf:RDF>
            <rdf:Description crs:Exposure2012="1"/>
            <rdf:Description crs:Contrast2012="20"></rdf:Description>
        </rdf:RDF></x:xmpmeta>"#;
        let s = read_xmp(src).unwrap().settings;
        assert_eq!(s.number("Exposure2012"), Some(1.0));
        assert_eq!(s.number("Contrast2012"), Some(20.0));
    }

    #[test]
    fn broken_documents_are_errors_not_panics() {
        for bad in [
            "<rdf:RDF><rdf:Description crs:A=\"1\">",
            "<rdf:RDF><rdf:Description crs:A=1/></rdf:RDF>",
            "<a></b>",
            "<!-- never closed",
            "<",
            "<rdf:RDF><rdf:Description><crs:A>1</rdf:Description></rdf:RDF>",
        ] {
            assert!(read_xmp(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bad_curve_points_are_not_a_curve() {
        let src = r#"<rdf:RDF><rdf:Description><crs:ToneCurvePV2012><rdf:Seq>
            <rdf:li>0, NaN</rdf:li><rdf:li>255, inf</rdf:li></rdf:Seq></crs:ToneCurvePV2012>
            </rdf:Description></rdf:RDF>"#;
        let s = read_xmp(src).unwrap().settings;
        assert_eq!(s.get("ToneCurvePV2012"), Some(&LrValue::Nested));
    }

    #[test]
    fn many_ampersands_decode_in_linear_time() {
        let text = "&".repeat(2_000_000) + ";";
        let start = std::time::Instant::now();
        assert_eq!(decode_entities(&text).len(), text.len());
        // Quadratic scanning took minutes here; linear takes milliseconds even unoptimized.
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn entities_are_decoded() {
        assert_eq!(
            decode_entities("a &lt;b&gt; &#65;&#x42; &bogus; &"),
            "a <b> AB &bogus; &"
        );
    }
}
