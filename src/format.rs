//! PHP and C `sprintf` placeholders: `%s`, `%d`, `%1$s`, `%05.2f`, `%%`.

use std::borrow::Cow;
use std::fmt::Write as _;

/// A value for a placeholder.
///
/// Strings, integers and floats convert into it with `From`, so you rarely name it:
/// `sprintf("%s has %d files", ("Ada", 3))`.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// Text.
    Str(String),
    /// A whole number.
    Int(i128),
    /// A floating-point number.
    Float(f64),
}

macro_rules! from_int {
    ($($type:ty),*) => {$(
        impl From<$type> for Arg {
            fn from(value: $type) -> Self {
                Self::Int(i128::from(value))
            }
        }
    )*};
}
from_int!(i8, i16, i32, i64, i128, u8, u16, u32, u64);

impl From<isize> for Arg {
    fn from(value: isize) -> Self {
        // `isize` is at most 64 bits on every platform Rust supports.
        Self::Int(value as i128)
    }
}

impl From<usize> for Arg {
    fn from(value: usize) -> Self {
        Self::Int(value as i128)
    }
}

impl From<f32> for Arg {
    fn from(value: f32) -> Self {
        Self::Float(f64::from(value))
    }
}

impl From<f64> for Arg {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<&str> for Arg {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<String> for Arg {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

impl From<&String> for Arg {
    fn from(value: &String) -> Self {
        Self::Str(value.clone())
    }
}

impl From<Cow<'_, str>> for Arg {
    fn from(value: Cow<'_, str>) -> Self {
        Self::Str(value.into_owned())
    }
}

impl From<char> for Arg {
    fn from(value: char) -> Self {
        Self::Str(value.to_string())
    }
}

/// The values for a message's placeholders: `()`, an array or `Vec` of one type, a slice, or a
/// tuple of up to eight values of different types.
pub trait Args {
    /// The values, in order.
    fn into_args(self) -> Vec<Arg>;
}

impl Args for () {
    fn into_args(self) -> Vec<Arg> {
        Vec::new()
    }
}

impl<T: Into<Arg>, const N: usize> Args for [T; N] {
    fn into_args(self) -> Vec<Arg> {
        self.into_iter().map(Into::into).collect()
    }
}

impl<T: Into<Arg>> Args for Vec<T> {
    fn into_args(self) -> Vec<Arg> {
        self.into_iter().map(Into::into).collect()
    }
}

impl<T: Into<Arg> + Clone> Args for &[T] {
    fn into_args(self) -> Vec<Arg> {
        self.iter().cloned().map(Into::into).collect()
    }
}

macro_rules! tuple_args {
    ($($name:ident),+) => {
        impl<$($name: Into<Arg>),+> Args for ($($name,)+) {
            #[allow(non_snake_case, reason = "the type parameters double as the values' names")]
            fn into_args(self) -> Vec<Arg> {
                let ($($name,)+) = self;
                vec![$($name.into()),+]
            }
        }
    };
}
tuple_args!(A);
tuple_args!(A, B);
tuple_args!(A, B, C);
tuple_args!(A, B, C, D);
tuple_args!(A, B, C, D, E);
tuple_args!(A, B, C, D, E, F);
tuple_args!(A, B, C, D, E, F, G);
tuple_args!(A, B, C, D, E, F, G, H);

/// Fills `format`'s placeholders as PHP's `sprintf` does.
///
/// A placeholder is `%`, an optional argument number (`1$`), flags (`-` left-justifies, `+`
/// shows the sign, `0` or `'c` pads with `0` or `c` instead of spaces), an optional width, an
/// optional `.precision`, and one of these conversions:
///
/// | Conversion | Shows |
/// | --- | --- |
/// | `s` | the value as text; a precision cuts it to that many characters |
/// | `d`, `i` | a whole number; a float is truncated |
/// | `u` | a whole number, negative ones as unsigned 64-bit |
/// | `f`, `F` | a decimal number, with 6 decimals unless a precision says otherwise |
/// | `x`, `X`, `o`, `b` | a whole number in hex, upper-case hex, octal or binary |
/// | `c` | the character with that code |
/// | `%%` | a literal `%` |
///
/// Numbered placeholders (`%2$s`) take the argument at that position, starting at 1, and do not
/// move the counter that unnumbered ones (`%s`) use, so a translation can reorder its values.
///
/// Nothing panics: a placeholder without a matching argument, an unknown conversion or a lone `%`
/// stays in the output as written, and a text argument to a number conversion that does not read
/// as a number is shown as it is.
///
/// ```
/// use laravel_rust_gettext::sprintf;
///
/// assert_eq!(sprintf("%2$s, %1$s", &["world".into(), "Hello".into()]), "Hello, world");
/// assert_eq!(sprintf("%s: %05.1f%%", &["Load".into(), 9.26.into()]), "Load: 009.3%");
/// assert_eq!(sprintf("%s and %s", &["one".into()]), "one and %s");
/// ```
#[must_use]
pub fn sprintf(format: &str, args: &[Arg]) -> String {
    let mut output = String::with_capacity(format.len() + 16);
    let mut rest = format;
    let mut next = 0;
    while let Some(start) = rest.find('%') {
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(spec) = Spec::parse(rest) else {
            // An unknown or unfinished placeholder: show the `%` and carry on after it.
            output.push('%');
            rest = &rest[1..];
            continue;
        };
        let text = &rest[..spec.length];
        rest = &rest[spec.length..];
        if spec.conversion == '%' {
            output.push('%');
            continue;
        }
        let argument = match spec.position {
            Some(position) => position.checked_sub(1).and_then(|index| args.get(index)),
            None => {
                next += 1;
                args.get(next - 1)
            }
        };
        match argument {
            Some(argument) => spec.write(argument, &mut output),
            None => output.push_str(text),
        }
    }
    output.push_str(rest);
    output
}

/// One parsed placeholder.
struct Spec {
    /// The bytes it takes up, from the `%`.
    length: usize,
    position: Option<usize>,
    left: bool,
    plus: bool,
    pad: char,
    width: usize,
    precision: Option<usize>,
    conversion: char,
}

impl Spec {
    /// Parses the placeholder at the start of `text`, which begins with `%`.
    fn parse(text: &str) -> Option<Self> {
        let mut chars = text.char_indices().skip(1).peekable();
        let mut spec = Self {
            length: 0,
            position: None,
            left: false,
            plus: false,
            pad: ' ',
            width: 0,
            precision: None,
            conversion: '%',
        };

        let digits = |chars: &mut std::iter::Peekable<_>| -> Option<usize> {
            let mut value: Option<usize> = None;
            while let Some((_, c)) = chars.peek().copied()
                && let Some(digit) = char::to_digit(c, 10)
            {
                chars.next();
                value = Some(
                    value
                        .unwrap_or(0)
                        .checked_mul(10)?
                        .checked_add(digit as usize)?,
                );
            }
            value
        };

        // An argument number is digits followed by `$`; otherwise the digits were a width.
        let mut lookahead = chars.clone();
        if let Some(position) = digits(&mut lookahead)
            && lookahead.peek().map(|(_, c)| *c) == Some('$')
        {
            lookahead.next();
            spec.position = Some(position);
            chars = lookahead;
        }

        while let Some((_, c)) = chars.peek().copied() {
            match c {
                '-' => spec.left = true,
                '+' => spec.plus = true,
                '0' => spec.pad = '0',
                ' ' => spec.pad = ' ',
                '\'' => {
                    chars.next();
                    spec.pad = chars.peek()?.1;
                }
                _ => break,
            }
            chars.next();
        }

        spec.width = digits(&mut chars).unwrap_or(0);
        if chars.peek().map(|(_, c)| *c) == Some('.') {
            chars.next();
            spec.precision = Some(digits(&mut chars).unwrap_or(0));
        }

        let (index, conversion) = chars.next()?;
        if !"%sdiufFxXobc".contains(conversion) || (conversion == '%' && index != 1) {
            return None;
        }
        spec.conversion = conversion;
        spec.length = index + conversion.len_utf8();
        Some(spec)
    }

    fn write(&self, argument: &Arg, output: &mut String) {
        let mut body = String::new();
        let mut sign = "";
        let mut numeric = true;
        match self.conversion {
            's' => {
                numeric = false;
                body = match argument {
                    Arg::Str(text) => text.clone(),
                    Arg::Int(value) => value.to_string(),
                    Arg::Float(value) => value.to_string(),
                };
                if let Some(precision) = self.precision {
                    body = body.chars().take(precision).collect();
                }
            }
            'd' | 'i' => match integer(argument) {
                Some(value) => {
                    sign = sign_of(value < 0, self.plus);
                    body = value.unsigned_abs().to_string();
                }
                None => (body, numeric) = (text_of(argument), false),
            },
            'f' | 'F' => match float(argument) {
                Some(value) => {
                    sign = sign_of(value.is_sign_negative() && value != 0.0, self.plus);
                    let precision = self.precision.unwrap_or(6);
                    let _ = write!(body, "{:.precision$}", value.abs());
                }
                None => (body, numeric) = (text_of(argument), false),
            },
            'u' | 'x' | 'X' | 'o' | 'b' | 'c' => match integer(argument) {
                // Negative numbers show as their two's complement in 64 bits, as PHP does.
                Some(value) => {
                    let unsigned = u64::try_from(value).unwrap_or(value as i64 as u64);
                    match self.conversion {
                        'u' => body = unsigned.to_string(),
                        'x' => body = format!("{unsigned:x}"),
                        'X' => body = format!("{unsigned:X}"),
                        'o' => body = format!("{unsigned:o}"),
                        'b' => body = format!("{unsigned:b}"),
                        _ => {
                            numeric = false;
                            body = u32::try_from(unsigned)
                                .ok()
                                .and_then(char::from_u32)
                                .map(String::from)
                                .unwrap_or_default();
                        }
                    }
                }
                None => (body, numeric) = (text_of(argument), false),
            },
            _ => body = text_of(argument),
        }

        let length = sign.len() + body.chars().count();
        let fill = self.width.saturating_sub(length);
        let padding = || std::iter::repeat_n(self.pad, fill);
        if self.left {
            output.push_str(sign);
            output.push_str(&body);
            // Zeros after a number would change it, so a left-justified number pads with spaces.
            let pad = if numeric && self.pad == '0' {
                ' '
            } else {
                self.pad
            };
            output.extend(std::iter::repeat_n(pad, fill));
        } else if numeric && self.pad == '0' {
            output.push_str(sign);
            output.extend(padding());
            output.push_str(&body);
        } else {
            output.extend(padding());
            output.push_str(sign);
            output.push_str(&body);
        }
    }
}

const fn sign_of(negative: bool, plus: bool) -> &'static str {
    match (negative, plus) {
        (true, _) => "-",
        (false, true) => "+",
        (false, false) => "",
    }
}

fn text_of(argument: &Arg) -> String {
    match argument {
        Arg::Str(text) => text.clone(),
        Arg::Int(value) => value.to_string(),
        Arg::Float(value) => value.to_string(),
    }
}

/// The argument as a whole number: floats are truncated, and text must read as a number.
fn integer(argument: &Arg) -> Option<i128> {
    match argument {
        Arg::Int(value) => Some(*value),
        Arg::Float(value) => value.is_finite().then(|| value.trunc() as i128),
        Arg::Str(text) => {
            let text = text.trim();
            text.parse::<i128>()
                .ok()
                .or_else(|| float(&Arg::Str(text.to_owned())).map(|value| value.trunc() as i128))
        }
    }
}

/// The argument as a float: text must read as a finite number.
fn float(argument: &Arg) -> Option<f64> {
    match argument {
        Arg::Int(value) => Some(*value as f64),
        Arg::Float(value) => Some(*value),
        Arg::Str(text) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(template: &str, args: impl Args) -> String {
        sprintf(template, &args.into_args())
    }

    #[test]
    fn flags_width_and_precision() {
        assert_eq!(format("[%5s]", ["ab"]), "[   ab]");
        assert_eq!(format("[%-5s]", ["ab"]), "[ab   ]");
        assert_eq!(format("[%'*5s]", ["ab"]), "[***ab]");
        assert_eq!(format("[%.2s]", ["abcdef"]), "[ab]");
        assert_eq!(format("[%05d]", [-42]), "[-0042]");
        assert_eq!(format("[%-05d]", [42]), "[42   ]");
        assert_eq!(format("[%+d]", [42]), "[+42]");
        assert_eq!(format("[%.2f]", [1.23456]), "[1.23]");
        assert_eq!(format("[%f]", [1]), "[1.000000]");
        assert_eq!(format("[%08.3f]", [-1.5]), "[-001.500]");
        assert_eq!(
            format("%x %X %o %b %c", (255, 255, 8, 5, 65)),
            "ff FF 10 101 A"
        );
        assert_eq!(format("%u", [-1]), "18446744073709551615");
        assert_eq!(format("%d", [7.9]), "7");
        assert_eq!(format("%d", ["12"]), "12");
        assert_eq!(
            format("%d", ["twelve"]),
            "twelve",
            "text that is no number is shown as it is"
        );
    }

    #[test]
    fn unknown_or_unfinished_placeholders_stay() {
        assert_eq!(format("100%", ["x"]), "100%");
        assert_eq!(format("%y and %s", ["x"]), "%y and x");
        assert_eq!(format("%0$s", ["x"]), "%0$s");
        assert_eq!(format("%5", ["x"]), "%5");
        assert_eq!(format("%'", ["x"]), "%'");
        assert_eq!(
            format("%99999999999999999999999$s", ["x"]),
            "%99999999999999999999999$s"
        );
        assert_eq!(format("ünï %s cödé", ["ö"]), "ünï ö cödé");
    }
}
