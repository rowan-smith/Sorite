//! Names of languages in the names of files, and the forms of number that
//! a language has.

/// The codes of two letters of ISO 639-1, and the longer ones that are
/// common in translation files.
const LANGUAGES: &str = "aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch co cr cs cu cv cy da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi ho hr ht hu hy hz ia id ie ig ii ik in io is it iu iw ja ji jv jw ka kg ki kj kk kl km kn ko kr ks ku kv kw ky la lb lg li ln lo lt lu lv mg mh mi mk ml mn mo mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om or os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg sh si sk sl sm sn so sq sr ss st su sv sw ta te tg th ti tk tl tn to tr ts tt tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu ast bem ber brx ceb chr ckb csb cgg dsb ebo fil frp fur gsw haw hne hsb kab kmr kok lij lld lmo mai mfe mni nah nap nds nso pap pms sat sco scn shn sma szl tet tig tok tpi tzm vec yue zgh";

/// A language, with its script and region if they are named.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Locale {
    /// As it is written in the name: `pt-rBR`, `zh_Hans`.
    pub code: String,
    /// Small letters.
    pub language: String,
    /// `Hans`.
    pub script: Option<String>,
    /// `BR`.
    pub region: Option<String>,
}

impl Locale {
    /// What a part of a name says, if it is a language: `de`, `de-AT`,
    /// `de_AT`, `zh-Hans-CN`, `pt-rBR` and `b+sr+Latn`.
    pub fn of(code: &str) -> Option<Self> {
        let plain = code.strip_prefix("b+").unwrap_or(code);
        // gettext: `ca@valencia`.
        let (plain, more) = plain.split_once('@').unwrap_or((plain, ""));
        let mut parts = plain.split(['-', '_', '+']);
        let first = parts.next()?;
        let language = first.to_ascii_lowercase();
        let known = language.len() >= 2 && LANGUAGES.split(' ').any(|l| l == language);
        // `DE` alone is a country or a word.
        if !known || (first != language && plain.len() == first.len()) {
            return None;
        }
        let (mut script, mut region) = (None, None);
        for part in parts {
            let letters = part.chars().all(|c| c.is_ascii_alphabetic());
            let digits = part.chars().all(|c| c.is_ascii_digit());
            match part.len() {
                4 if letters && script.is_none() && region.is_none() => {
                    let mut s = part.to_ascii_lowercase();
                    s[..1].make_ascii_uppercase();
                    script = Some(s);
                }
                2 if letters && region.is_none() => region = Some(part.to_ascii_uppercase()),
                3 if digits && region.is_none() => region = Some(part.to_owned()),
                3 if part.starts_with('r') && letters && region.is_none() => {
                    region = Some(part[1..].to_ascii_uppercase());
                }
                _ => return None,
            }
        }
        if script.is_none() && ["latin", "cyrillic"].contains(&more) {
            script = Some(if more == "latin" { "Latn" } else { "Cyrl" }.into());
        }
        Some(Self {
            code: code.to_owned(),
            language: match language.as_str() {
                // Old codes that Java and Android still write.
                "iw" => "he".into(),
                "in" => "id".into(),
                "ji" => "yi".into(),
                _ => language,
            },
            script,
            region,
        })
    }

    /// `de-AT`, the same for all formats.
    pub fn tag(&self) -> String {
        let more = self.script.iter().chain(&self.region);
        more.fold(self.language.clone(), |tag, part| tag + "-" + part)
    }

    /// Whether a text in `other` is used when this one has none: `de` for
    /// `de-AT`.
    pub(crate) fn is_within(&self, other: &Self) -> bool {
        self.language == other.language
            && self.tag() != other.tag()
            && other
                .region
                .as_ref()
                .is_none_or(|r| Some(r) == self.region.as_ref())
            && other
                .script
                .as_ref()
                .is_none_or(|s| Some(s) == self.script.as_ref())
    }
}

/// The forms that whole numbers need in a language, after the Unicode
/// CLDR, and of these the ones that only very large numbers need. `None`
/// when the language is not in this list.
pub fn plural_forms(language: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    let has = |list: &str| list.split(' ').any(|l| l == language);
    Some(
        if has("bm bo dz id ig ii ja jv jw km ko lo ms my sg su th to tpi vi wo yo yue zh") {
            (&["other"], &[])
        } else if has("ca es fr it lld pt scn vec") {
            (&["one", "other"], &["many"])
        } else if has("be pl ru uk") {
            (&["one", "few", "many"], &[])
        } else if has("bs cs hr lt mo ro sh sk sr") {
            (&["one", "few", "other"], &[])
        } else if has("lv") {
            (&["zero", "one", "other"], &[])
        } else if has("dsb gd hsb sl") {
            (&["one", "two", "few", "other"], &[])
        } else if has("he iu se sma") {
            (&["one", "two", "other"], &[])
        } else if has("br ga mt") {
            (&["one", "two", "few", "many", "other"], &[])
        } else if has("ar cy kw") {
            (&["zero", "one", "two", "few", "many", "other"], &[])
        } else if has(
            "af ak am an as ast az bem bg bn brx ce ceb cgg chr ckb da de dv ee el en eo et eu fa ff fi fil fo fur fy gl gsw gu ha haw hi hu hy ia ie io is ka kab kk kl kn kok ks ku ky lb lg lij ln mg mk ml mn mr nah nb nd ne nl nn no nr nso ny om or os pa pap ps rm sc sd si sn so sq ss st sv sw ta te ti tig tk tl tn tr ts tzm ug ur uz ve vo wa xh yi zu",
        ) {
            (&["one", "other"], &[])
        } else {
            return None;
        },
    )
}
