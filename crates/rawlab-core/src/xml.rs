//! The small pieces of XML that rawlab reads and writes by hand (presets, XMP sidecars):
//! escaping text and decoding entities. Not a general XML library.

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

/// `s` with the characters XML gives a meaning to replaced by entities, for text and
/// attribute values.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_text_decodes_back() {
        let text = "Tom & \"Jerry\" <'cat'> &amp; done";
        assert_eq!(
            escape(text),
            "Tom &amp; &quot;Jerry&quot; &lt;&apos;cat&apos;&gt; &amp;amp; done"
        );
        assert_eq!(decode_entities(&escape(text)), text);
    }
}
