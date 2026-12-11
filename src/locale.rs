//! Locale names: gettext folder names (`de_DE`, `sr_RS@latin`) and BCP 47 tags (`de-DE`), and
//! matching what a browser or user asks for against the locales on offer.

/// A locale's parts, lower-cased, for matching.
#[derive(Debug, PartialEq, Eq)]
struct Parts {
    language: String,
    script: Option<String>,
    region: Option<String>,
    variants: Vec<String>,
}

impl Parts {
    /// Reads a folder name or tag: `de`, `de-DE`, `de_DE`, `de_DE.UTF-8`, `sr_RS@latin`,
    /// `sr-Latn-RS`. `None` when it doesn't start with a language.
    fn parse(name: &str) -> Option<Self> {
        let (name, modifier) = match name.split_once('@') {
            Some((name, modifier)) => (name, Some(modifier)),
            None => (name, None),
        };
        // `de_DE.UTF-8`: the codeset says nothing about the language.
        let name = name.split_once('.').map_or(name, |(name, _)| name);
        let mut subtags = name.split(['-', '_']);
        let language = subtags.next()?.to_ascii_lowercase();
        if language.is_empty() || !language.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return None;
        }
        let mut parts = Self {
            language,
            script: None,
            region: None,
            variants: Vec::new(),
        };
        for subtag in subtags {
            let alphabetic = subtag.bytes().all(|byte| byte.is_ascii_alphabetic());
            let numeric = subtag.bytes().all(|byte| byte.is_ascii_digit());
            if parts.script.is_none() && parts.region.is_none() && subtag.len() == 4 && alphabetic {
                parts.script = Some(subtag.to_ascii_lowercase());
            } else if parts.region.is_none()
                && ((subtag.len() == 2 && alphabetic) || (subtag.len() == 3 && numeric))
            {
                parts.region = Some(subtag.to_ascii_lowercase());
            } else if !subtag.is_empty() {
                parts.variants.push(subtag.to_ascii_lowercase());
            }
        }
        match modifier.map(str::to_ascii_lowercase).as_deref() {
            Some("latin") => parts.script = Some("latn".to_owned()),
            Some("cyrillic") => parts.script = Some("cyrl".to_owned()),
            // Such as `ca_ES@valencia`, which BCP 47 writes `ca-ES-valencia`.
            Some(variant)
                if (5..=8).contains(&variant.len())
                    && variant.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
            {
                parts.variants.push(variant.to_owned());
            }
            _ => {}
        }
        Some(parts)
    }

    /// The same language, script and region, ignoring variants.
    fn same_locale(&self, other: &Self) -> bool {
        self.language == other.language
            && self.script == other.script
            && self.region == other.region
    }

    /// The same language, in a script that doesn't contradict the other's.
    fn same_language(&self, other: &Self) -> bool {
        self.language == other.language
            && (self.script.is_none() || other.script.is_none() || self.script == other.script)
    }

    fn tag(&self) -> String {
        let mut tag = self.language.clone();
        if let Some(script) = &self.script {
            tag.push('-');
            let mut letters = script.chars();
            tag.extend(letters.next().map(|first| first.to_ascii_uppercase()));
            tag.extend(letters);
        }
        if let Some(region) = &self.region {
            tag.push('-');
            tag.push_str(&region.to_ascii_uppercase());
        }
        for variant in &self.variants {
            tag.push('-');
            tag.push_str(variant);
        }
        tag
    }
}

/// The BCP 47 tag of a gettext locale name, for HTML's `lang` attribute and ICU-based formatting:
/// `de_DE` → `de-DE`, `sr_RS@latin` → `sr-Latn-RS`, `ca_ES@valencia` → `ca-ES-valencia`,
/// `pt_BR.UTF-8` → `pt-BR`.
///
/// A name that doesn't start with a language is returned with `_` replaced by `-`.
///
/// ```
/// use laravel_rust_gettext::bcp47_tag;
///
/// assert_eq!(bcp47_tag("de_DE"), "de-DE");
/// assert_eq!(bcp47_tag("sr_RS@latin"), "sr-Latn-RS");
/// assert_eq!(bcp47_tag("en"), "en");
/// ```
#[must_use]
pub fn bcp47_tag(locale: &str) -> String {
    Parts::parse(locale).map_or_else(|| locale.replace('_', "-"), |parts| parts.tag())
}

/// Finds the locale on offer that best matches one tag.
///
/// An exact match (same language, script and region) wins; otherwise a locale of the same
/// language, preferring, in order, one in `preferred`, one in the script asked for, one without a
/// region, the default, and the first in `offered`'s order.
pub(crate) fn find<'a>(
    offered: &[&'a str],
    wanted: &str,
    default: &str,
    preferred: &[&str],
) -> Option<&'a str> {
    let wanted = Parts::parse(wanted)?;
    let parsed: Vec<(&str, Parts)> = offered
        .iter()
        .filter_map(|name| Some((*name, Parts::parse(name)?)))
        .collect();
    if let Some((name, _)) = parsed.iter().find(|(_, parts)| parts.same_locale(&wanted)) {
        return Some(name);
    }
    let same_language: Vec<&(&str, Parts)> = parsed
        .iter()
        .filter(|(_, parts)| parts.same_language(&wanted))
        .collect();
    let pick = |accept: &dyn Fn(&str, &Parts) -> bool| {
        same_language
            .iter()
            .find(|(name, parts)| accept(name, parts))
            .map(|(name, _)| *name)
    };
    preferred
        .iter()
        .find_map(|preferred| {
            let preferred = Parts::parse(preferred)?;
            pick(&|_, parts| parts.same_locale(&preferred))
        })
        .or_else(|| {
            let script = wanted.script.as_ref()?;
            pick(&|_, parts| parts.script.as_ref() == Some(script))
        })
        .or_else(|| pick(&|_, parts| parts.region.is_none() && parts.script.is_none()))
        .or_else(|| pick(&|name, _| name == default))
        .or_else(|| pick(&|_, _| true))
}

/// The language ranges of an `Accept-Language` header, most wanted first. Ranges with `q=0`, a
/// `q` that isn't a number from 0 to 1, and the wildcard `*` are left out.
fn ranges(header: &str) -> Vec<&str> {
    let mut ranges: Vec<(&str, u16)> = header
        .split(',')
        .filter_map(|item| {
            let mut params = item.split(';');
            let range = params.next()?.trim();
            if range.is_empty() || range == "*" {
                return None;
            }
            let mut quality = 1000;
            for param in params {
                let Some((name, value)) = param.split_once('=') else {
                    continue;
                };
                if name.trim().eq_ignore_ascii_case("q") {
                    quality = parse_quality(value.trim())?;
                }
            }
            (quality > 0).then_some((range, quality))
        })
        .collect();
    // Stable: ranges with the same quality keep the header's order.
    ranges.sort_by_key(|(_, quality)| std::cmp::Reverse(*quality));
    ranges.into_iter().map(|(range, _)| range).collect()
}

/// A `q` value in thousandths, as RFC 9110 writes it: `0`, `0.5`, `1`, `1.000`.
fn parse_quality(value: &str) -> Option<u16> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if fraction.len() > 3 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let thousandths = format!("{fraction:0<3}").parse::<u16>().ok()?;
    match whole {
        "0" => Some(thousandths),
        "1" if thousandths == 0 => Some(1000),
        _ => None,
    }
}

/// The locale on offer that an `Accept-Language` header asks for most, see
/// [`Gettext::negotiate`](crate::Gettext::negotiate).
pub(crate) fn negotiate<'a>(offered: &[&'a str], header: &str, default: &str) -> Option<&'a str> {
    let ranges = ranges(header);
    ranges
        .iter()
        .enumerate()
        .find_map(|(index, range)| find(offered, range, default, &ranges[index + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags() {
        assert_eq!(bcp47_tag("de_DE"), "de-DE");
        assert_eq!(bcp47_tag("pt_BR.UTF-8"), "pt-BR");
        assert_eq!(bcp47_tag("sr_RS@latin"), "sr-Latn-RS");
        assert_eq!(bcp47_tag("sr_RS@cyrillic"), "sr-Cyrl-RS");
        assert_eq!(bcp47_tag("ca_ES@valencia"), "ca-ES-valencia");
        assert_eq!(bcp47_tag("zh_Hant_TW"), "zh-Hant-TW");
        assert_eq!(bcp47_tag("es_419"), "es-419");
        assert_eq!(
            bcp47_tag("de_DE@euro"),
            "de-DE",
            "a modifier BCP 47 can't express is dropped"
        );
        assert_eq!(bcp47_tag("_x"), "-x");
    }

    #[test]
    fn quality_values() {
        assert_eq!(parse_quality("0.5"), Some(500));
        assert_eq!(parse_quality("1"), Some(1000));
        assert_eq!(parse_quality("1.000"), Some(1000));
        assert_eq!(parse_quality("0"), Some(0));
        assert_eq!(parse_quality("0.123"), Some(123));
        assert_eq!(parse_quality("1.5"), None);
        assert_eq!(parse_quality("0.1234"), None);
        assert_eq!(parse_quality("high"), None);
        assert_eq!(
            ranges("fr;q=0.5, de, en;q=0, *;q=0.1, it;q=x"),
            ["de", "fr"]
        );
    }

    #[test]
    fn a_range_prefers_a_locale_named_later_in_the_header() {
        let offered = ["de_AT", "de_DE", "en_US"];
        assert_eq!(
            negotiate(&offered, "de-CH, de-DE;q=0.9", "en_US"),
            Some("de_DE")
        );
        assert_eq!(
            negotiate(&offered, "de-CH", "en_US"),
            Some("de_AT"),
            "else the first"
        );
        assert_eq!(
            negotiate(&["de", "de_DE"], "de-CH", "en_US"),
            Some("de"),
            "a locale without a region before that"
        );
    }

    #[test]
    fn scripts_must_not_contradict() {
        let offered = ["sr_RS", "sr_RS@latin"];
        assert_eq!(negotiate(&offered, "sr-Latn", "en"), Some("sr_RS@latin"));
        assert_eq!(negotiate(&offered, "sr-Latn-RS", "en"), Some("sr_RS@latin"));
        assert_eq!(negotiate(&offered, "sr-RS", "en"), Some("sr_RS"));
    }
}
