//! `Plural-Forms` headers: `nplurals=N; plural=EXPR;`.

use std::fmt;

/// The deepest expression accepted, counting each nested `?:`, parenthesis, `!` and chained
/// operator. Real headers stay far below it (Arabic's, among the longest, is about 15); the limit
/// keeps a hostile header from exhausting the stack.
const MAX_DEPTH: usize = 128;

/// The plural rule of a catalog, parsed from its `Plural-Forms` header.
///
/// The expression is the C subset gettext uses, over the unsigned count `n`: `?:`, `||`, `&&`,
/// `==`, `!=`, `<`, `>`, `<=`, `>=`, `+`, `-`, `*`, `/`, `%`, unary `!`, parentheses and integer
/// literals. Arithmetic wraps, as C's unsigned arithmetic does.
///
/// ```
/// use laravel_rust_gettext::PluralForms;
///
/// let czech = PluralForms::parse("nplurals=3; plural=(n==1) ? 0 : (n>=2 && n<=4) ? 1 : 2;").unwrap();
///
/// assert_eq!(czech.nplurals(), 3);
/// assert_eq!(czech.index(1), 0);
/// assert_eq!(czech.index(3), 1);
/// assert_eq!(czech.index(5), 2);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralForms {
    nplurals: usize,
    expression: Expr,
}

impl PluralForms {
    /// Parses a `Plural-Forms` value such as `nplurals=2; plural=(n != 1);`.
    ///
    /// # Errors
    ///
    /// Returns a description of the problem when `nplurals` or `plural` is missing, `nplurals` is
    /// not a number from 1 to 255, or the expression is not valid.
    pub fn parse(header: &str) -> Result<Self, String> {
        let mut nplurals = None;
        let mut plural = None;
        for part in header.split(';') {
            let Some((name, value)) = part.split_once('=') else {
                if part.trim().is_empty() {
                    continue;
                }
                return Err(format!("`{}` is not `name=value`", part.trim()));
            };
            match name.trim() {
                "nplurals" => nplurals = Some(value.trim()),
                "plural" => plural = Some(value.trim()),
                _ => {}
            }
        }

        let nplurals = nplurals.ok_or("`nplurals` is missing")?;
        let nplurals = nplurals
            .parse::<usize>()
            .ok()
            .filter(|count| (1..=255).contains(count))
            .ok_or_else(|| format!("`nplurals={nplurals}` is not a number from 1 to 255"))?;
        let plural = plural.ok_or("`plural` is missing")?;
        let expression = Parser::new(plural)?.parse()?;

        Ok(Self {
            nplurals,
            expression,
        })
    }

    /// The `n != 1` rule gettext uses when a catalog has no `Plural-Forms` header.
    #[must_use]
    pub fn germanic() -> Self {
        Self {
            nplurals: 2,
            expression: Expr::Binary(Op::Ne, Box::new(Expr::N), Box::new(Expr::Number(1))),
        }
    }

    /// How many plural forms the catalog has.
    #[must_use]
    pub const fn nplurals(&self) -> usize {
        self.nplurals
    }

    /// The form to use for `n`.
    ///
    /// When the expression divides by zero or names a form past `nplurals`, the last form is used,
    /// so a faulty header never panics.
    #[must_use]
    pub fn index(&self, n: u64) -> usize {
        self.expression
            .evaluate(n)
            .and_then(|index| usize::try_from(index).ok())
            .filter(|index| *index < self.nplurals)
            .unwrap_or(self.nplurals - 1)
    }
}

impl Default for PluralForms {
    fn default() -> Self {
        Self::germanic()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl Op {
    /// Applies the operator to evaluated operands, or `None` on division by zero.
    fn apply(self, left: u64, right: u64) -> Option<u64> {
        Some(match self {
            Self::Or => u64::from(left != 0 || right != 0),
            Self::And => u64::from(left != 0 && right != 0),
            Self::Eq => u64::from(left == right),
            Self::Ne => u64::from(left != right),
            Self::Lt => u64::from(left < right),
            Self::Gt => u64::from(left > right),
            Self::Le => u64::from(left <= right),
            Self::Ge => u64::from(left >= right),
            Self::Add => left.wrapping_add(right),
            Self::Sub => left.wrapping_sub(right),
            Self::Mul => left.wrapping_mul(right),
            Self::Div => left.checked_div(right)?,
            Self::Rem => left.checked_rem(right)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Expr {
    N,
    Number(u64),
    Not(Box<Self>),
    Binary(Op, Box<Self>, Box<Self>),
    Ternary(Box<Self>, Box<Self>, Box<Self>),
}

impl Expr {
    /// The value for `n`, or `None` on division by zero.
    fn evaluate(&self, n: u64) -> Option<u64> {
        Some(match self {
            Self::N => n,
            Self::Number(value) => *value,
            Self::Not(operand) => u64::from(operand.evaluate(n)? == 0),
            Self::Ternary(condition, then, otherwise) => {
                if condition.evaluate(n)? != 0 {
                    then.evaluate(n)?
                } else {
                    otherwise.evaluate(n)?
                }
            }
            Self::Binary(op, left, right) => {
                let left = left.evaluate(n)?;
                // `||` and `&&` skip their right side, as in C, so `n == 0 || 1 / n` never divides by zero.
                match (op, left != 0) {
                    (Op::Or, true) => 1,
                    (Op::And, false) => 0,
                    _ => op.apply(left, right.evaluate(n)?)?,
                }
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    N,
    Number(u64),
    Op(&'static str),
    Open,
    Close,
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::N => f.write_str("n"),
            Self::Number(value) => write!(f, "{value}"),
            Self::Op(op) => f.write_str(op),
            Self::Open => f.write_str("("),
            Self::Close => f.write_str(")"),
        }
    }
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    const OPERATORS: [&str; 18] = [
        "||", "&&", "==", "!=", "<=", ">=", "<", ">", "+", "-", "*", "/", "%", "!", "?", ":", "(",
        ")",
    ];
    let mut tokens = Vec::new();
    let mut rest = source.trim_start();
    while let Some(next) = rest.chars().next() {
        if next == 'n' {
            tokens.push(Token::N);
            rest = &rest[1..];
        } else if next.is_ascii_digit() {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            let value = rest[..end]
                .parse()
                .map_err(|_| format!("the number `{}` is too large", &rest[..end]))?;
            tokens.push(Token::Number(value));
            rest = &rest[end..];
        } else if let Some(op) = OPERATORS.iter().find(|op| rest.starts_with(**op)) {
            tokens.push(match *op {
                "(" => Token::Open,
                ")" => Token::Close,
                op => Token::Op(op),
            });
            rest = &rest[op.len()..];
        } else {
            return Err(format!("unexpected `{next}` in the plural expression"));
        }
        rest = rest.trim_start();
    }
    Ok(tokens)
}

/// A recursive-descent parser for C's precedence levels, lowest first: `?:`, `||`, `&&`,
/// equality, relational, additive, multiplicative, unary `!`.
struct Parser {
    tokens: Vec<Token>,
    position: usize,
    depth: usize,
}

const LEVELS: [&[(&str, Op)]; 6] = [
    &[("||", Op::Or)],
    &[("&&", Op::And)],
    &[("==", Op::Eq), ("!=", Op::Ne)],
    &[("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)],
    &[("+", Op::Add), ("-", Op::Sub)],
    &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Rem)],
];

impl Parser {
    fn new(source: &str) -> Result<Self, String> {
        Ok(Self {
            tokens: tokenize(source)?,
            position: 0,
            depth: 0,
        })
    }

    fn parse(mut self) -> Result<Expr, String> {
        let expression = self.ternary()?;
        match self.peek() {
            None => Ok(expression),
            Some(token) => Err(format!("unexpected `{token}` after the plural expression")),
        }
    }

    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.position).copied()
    }

    fn eat(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Some(Token::Op(token)) if token == op) {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn descend(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the plural expression is nested too deeply".to_owned());
        }
        Ok(())
    }

    fn ternary(&mut self) -> Result<Expr, String> {
        self.descend()?;
        let condition = self.binary(0)?;
        let expression = if self.eat("?") {
            let then = self.ternary()?;
            if !self.eat(":") {
                return Err("`?` without a matching `:`".to_owned());
            }
            let otherwise = self.ternary()?;
            Expr::Ternary(Box::new(condition), Box::new(then), Box::new(otherwise))
        } else {
            condition
        };
        self.depth -= 1;
        Ok(expression)
    }

    fn binary(&mut self, level: usize) -> Result<Expr, String> {
        let Some(operators) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        let entered = self.depth;
        while let Some(op) = operators
            .iter()
            .find(|(text, _)| self.eat(text))
            .map(|(_, op)| *op)
        {
            // A chain such as `n+n+n` nests to the left, so each link counts as a level.
            self.descend()?;
            let right = self.binary(level + 1)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        self.depth = entered;
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("!") {
            self.descend()?;
            let operand = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Not(Box::new(operand)));
        }
        match self.peek() {
            Some(Token::N) => {
                self.position += 1;
                Ok(Expr::N)
            }
            Some(Token::Number(value)) => {
                self.position += 1;
                Ok(Expr::Number(value))
            }
            Some(Token::Open) => {
                self.position += 1;
                let inner = self.ternary()?;
                if self.peek() != Some(Token::Close) {
                    return Err("`(` without a matching `)`".to_owned());
                }
                self.position += 1;
                Ok(inner)
            }
            Some(token) => Err(format!("unexpected `{token}` in the plural expression")),
            None => Err("the plural expression ends too early".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forms(header: &str) -> PluralForms {
        PluralForms::parse(header).unwrap_or_else(|error| panic!("{header}: {error}"))
    }

    #[test]
    fn precedence_follows_c() {
        let rule = forms("nplurals=10; plural=1 + 2 * 3 == 7 && !0 ? 4 - 1 - 1 : 9;");
        assert_eq!(
            rule.index(0),
            2,
            "subtraction is left-associative and && binds below =="
        );

        let rule = forms("nplurals=10; plural=n % 3 ? n > 4 ? 1 : 2 : 3;");
        assert_eq!(rule.index(5), 1);
        assert_eq!(rule.index(4), 2);
        assert_eq!(rule.index(6), 3);
    }

    #[test]
    fn faulty_expressions_use_the_last_form() {
        let rule = forms("nplurals=2; plural=n / 0;");
        assert_eq!(rule.index(5), 1);
        let rule = forms("nplurals=3; plural=n % (n - n);");
        assert_eq!(rule.index(5), 2);
        let rule = forms("nplurals=2; plural=n;");
        assert_eq!(rule.index(7), 1, "past nplurals");
        let rule = forms("nplurals=2; plural=n == 0 || 1 / 0;");
        assert_eq!(rule.index(0), 1, "short-circuit skips the division");
    }

    #[test]
    fn rejects_bad_headers() {
        for header in [
            "plural=n != 1;",
            "nplurals=2;",
            "nplurals=0; plural=0;",
            "nplurals=x; plural=0;",
            "nplurals=2; plural=n !=;",
            "nplurals=2; plural=(n != 1;",
            "nplurals=2; plural=n ? 1;",
            "nplurals=2; plural=n $ 1;",
            "nplurals=2; plural=n 1;",
            "nplurals=2; plural=99999999999999999999999;",
        ] {
            assert!(PluralForms::parse(header).is_err(), "{header}");
        }
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let deep = format!(
            "nplurals=2; plural={}n{};",
            "(".repeat(10_000),
            ")".repeat(10_000)
        );
        assert!(PluralForms::parse(&deep).is_err());
        let long = format!("nplurals=2; plural=n{};", "+n".repeat(10_000));
        assert!(PluralForms::parse(&long).is_err());
        let negations = format!("nplurals=2; plural={}n;", "!".repeat(10_000));
        assert!(PluralForms::parse(&negations).is_err());
    }

    #[test]
    fn arithmetic_wraps_instead_of_panicking() {
        let rule = forms("nplurals=2; plural=n - 1 > 5;");
        assert_eq!(rule.index(0), 1, "0 - 1 wraps to a large number");
        assert_eq!(rule.index(u64::MAX), 1);
        let rule = forms("nplurals=2; plural=n * n + 18446744073709551615 == 0;");
        assert_eq!(rule.index(1), 1);
    }
}
