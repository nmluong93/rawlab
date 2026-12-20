//! The sidecar document: building it, sealing it with a digest of its own contents, and
//! telling a sidecar rawlab wrote (and nothing changed since) from any other.

use crate::catalog::{ColorLabel, Flag};
use crate::recipe::{EditRecipe, RecipeError};
use crate::xml::{decode_entities, escape};

/// rawlab's XMP namespace. Only an identifier: nothing is ever fetched from it.
const NAMESPACE: &str = "http://rawlab.invalid/ns/1.0/";
const RECIPE_OPEN: &str = "<rawlab:Recipe>";
const RECIPE_CLOSE: &str = "</rawlab:Recipe>";
const DIGEST: &str = "rawlab:Digest=\"";
const ORIGINAL: &str = "rawlab:Original=\"";
/// The digest's place while the digest is computed: the document is hashed with this in it.
const UNSEALED: &str = "0000000000000000";

/// What a sidecar says about one photo.
#[derive(Debug, Clone, Copy)]
pub struct SidecarData<'a> {
    /// The original's file name (`DSC01.ARW`), so a sidecar shared by two originals of the
    /// same name (`DSC01.ARW`, `DSC01.DNG`) is noticed.
    pub original: &'a str,
    /// Stars, 0 to 5.
    pub rating: u8,
    pub flag: Flag,
    pub label: ColorLabel,
    pub keywords: &'a [String],
    /// The photo's edits; `None` when it has none.
    pub recipe: Option<&'a EditRecipe>,
}

/// The sidecar document for `data`, sealed.
pub(super) fn sidecar_xml(data: &SidecarData) -> String {
    // A rejected photo is rated -1, as Bridge and other apps read it; rawlab keeps its stars.
    let xmp_rating = match data.flag {
        Flag::Reject => -1,
        _ => i32::from(data.rating),
    };
    let flag = match data.flag {
        Flag::Unflagged => "none",
        Flag::Pick => "pick",
        Flag::Reject => "reject",
    };
    let mut x = String::new();
    x.push_str("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    x.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"rawlab\">\n");
    x.push_str(" <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    x.push_str("  <rdf:Description rdf:about=\"\"\n");
    x.push_str("    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n");
    x.push_str("    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n");
    x.push_str(&format!("    xmlns:rawlab=\"{NAMESPACE}\"\n"));
    x.push_str("    xmp:CreatorTool=\"rawlab\"\n");
    x.push_str(&format!("    xmp:Rating=\"{xmp_rating}\"\n"));
    if data.label != ColorLabel::None {
        x.push_str(&format!("    xmp:Label=\"{}\"\n", data.label.name()));
    }
    x.push_str(&format!("    {ORIGINAL}{}\"\n", escape(data.original)));
    x.push_str(&format!("    rawlab:Rating=\"{}\"\n", data.rating));
    x.push_str(&format!("    rawlab:Flag=\"{flag}\"\n"));
    x.push_str(&format!("    {DIGEST}{UNSEALED}\">\n"));
    if !data.keywords.is_empty() {
        x.push_str("   <dc:subject>\n    <rdf:Bag>\n");
        for k in data.keywords {
            x.push_str(&format!("     <rdf:li>{}</rdf:li>\n", escape(k)));
        }
        x.push_str("    </rdf:Bag>\n   </dc:subject>\n");
    }
    if let Some(recipe) = data.recipe {
        x.push_str(&format!(
            "   {RECIPE_OPEN}{}{RECIPE_CLOSE}\n",
            escape(&recipe.to_json())
        ));
    }
    x.push_str("  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n");
    let digest = format!("{:016x}", fnv1a(x.as_bytes()));
    x.replacen(&format!("{DIGEST}{UNSEALED}"), &format!("{DIGEST}{digest}"), 1)
}

/// Whether `text` is a sidecar rawlab wrote that nothing has changed since: its digest still
/// matches. Another app that merged its own data into it (keeping rawlab's namespace, as XMP
/// toolkits do) changed it, so it is no longer rawlab's to replace.
pub(super) fn is_own_sidecar(text: &str) -> bool {
    let Some(at) = text.find(DIGEST).map(|i| i + DIGEST.len()) else {
        return false;
    };
    let Some(stored) = text.get(at..at + UNSEALED.len()) else {
        return false;
    };
    let unsealed = format!("{}{UNSEALED}{}", &text[..at], &text[at + UNSEALED.len()..]);
    format!("{:016x}", fnv1a(unsealed.as_bytes())) == stored
}

/// The original's file name a rawlab sidecar names.
pub(super) fn sidecar_original(text: &str) -> Option<String> {
    let at = text.find(ORIGINAL)? + ORIGINAL.len();
    let len = text[at..].find('"')?;
    Some(decode_entities(&text[at..at + len]))
}

/// The edits stored in a rawlab sidecar: `None` when it holds none (or is not rawlab's), an
/// error when they cannot be read (from a newer rawlab, or damaged).
pub fn sidecar_recipe(text: &str) -> Option<Result<EditRecipe, RecipeError>> {
    if !text.contains(NAMESPACE) {
        return None;
    }
    let start = text.find(RECIPE_OPEN)? + RECIPE_OPEN.len();
    let len = text[start..].find(RECIPE_CLOSE)?;
    Some(EditRecipe::from_json(&decode_entities(&text[start..start + len])))
}

/// 64-bit FNV-1a: enough to notice any change to a sidecar, not a security measure.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}
