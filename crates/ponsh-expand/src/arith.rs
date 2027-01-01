//! Arithmetic expressions: the language of `$(( ))`, `(( ))` and array subscripts.
//!
//! Values are 64-bit signed integers and overflow wraps, as in bash.

use std::borrow::Cow;
use std::fmt;

/// An error in an arithmetic expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArithError {
    message: String,
    kind: Kind,
}

/// What an [`ArithError`] is about, where that makes a difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Expression,
    Unset,
    Refused,
    Name,
    Stopped,
}

impl ArithError {
    /// Creates an error with the given message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        ArithError {
            message: message.into(),
            kind: Kind::Expression,
        }
    }

    /// Creates the error for an assignment that cannot be made, whatever the value is.
    #[must_use]
    pub fn refused(message: impl Into<String>) -> Self {
        ArithError {
            message: message.into(),
            kind: Kind::Refused,
        }
    }

    /// Creates the error for the variable `name`, which has no value where one is required.
    #[must_use]
    pub fn unset(name: &str) -> Self {
        ArithError {
            message: format!("{name}: unbound variable"),
            kind: Kind::Unset,
        }
    }

    /// Creates the error for a name that does not lead to a variable to assign to.
    #[must_use]
    pub fn name(message: impl Into<String>) -> Self {
        ArithError {
            message: message.into(),
            kind: Kind::Name,
        }
    }

    /// Creates the error for an expansion that ended the command, as the environment knows.
    /// The cause was reported where it happened.
    #[must_use]
    pub fn stopped() -> Self {
        ArithError {
            message: "the expansion was given up".to_owned(),
            kind: Kind::Stopped,
        }
    }

    /// Whether the error ends more than the command it is in, also one that goes on after other
    /// errors: a variable has no value, or an expansion ended the command.
    #[must_use]
    pub fn is_fatal(&self) -> bool {
        matches!(self.kind, Kind::Unset | Kind::Stopped)
    }

    /// Whether the error is that an expansion ended the command.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.kind == Kind::Stopped
    }

    /// Whether the error is that a variable has no value.
    #[must_use]
    pub fn is_unset(&self) -> bool {
        self.kind == Kind::Unset
    }

    /// Whether the error is that a name does not lead to a variable to assign to.
    #[must_use]
    pub fn is_name(&self) -> bool {
        self.kind == Kind::Name
    }

    /// Whether the error is that an assignment cannot be made.
    #[must_use]
    pub fn is_refused(&self) -> bool {
        self.kind == Kind::Refused
    }
}

impl fmt::Display for ArithError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ArithError {}

type Result<T> = std::result::Result<T, ArithError>;

/// An element of an array that an expression is about to assign.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element<'s> {
    /// The value it has now; `None` when unset.
    pub value: Option<Vec<u8>>,
    /// A subscript that names this element, whatever the expression does before it assigns, and
    /// that has no effects.
    pub subscript: Cow<'s, [u8]>,
}

/// The variables an expression reads and assigns.
pub trait Env {
    /// The value of `name`, or of its element `subscript`; `None` when unset.
    ///
    /// The subscript is the text between the brackets. Whether it is an expression or a key
    /// depends on the kind of array, which only the shell knows.
    ///
    /// # Errors
    ///
    /// Returns an error when the shell forbids the read, as with `set -u`.
    fn get(&mut self, name: &str, subscript: Option<&[u8]>) -> Result<Option<Vec<u8>>>;

    /// Reads the element `subscript` of `name` as [`Env::get`] does, for an expression that then
    /// assigns to it with the subscript that is returned. So the effects of `subscript` come once.
    ///
    /// # Errors
    ///
    /// Returns an error when the shell forbids the read, or the subscript cannot be evaluated.
    fn get_to_update<'s>(&mut self, name: &str, subscript: &'s [u8]) -> Result<Element<'s>>;

    /// Assigns `value` to `name`, or to its element `subscript`.
    ///
    /// # Errors
    ///
    /// Returns an error when the shell forbids the assignment, as for a read-only variable.
    fn set(&mut self, name: &str, subscript: Option<&[u8]>, value: i64) -> Result<()>;
}

/// A parsed expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expr(Node);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Number(i64),
    Variable(Variable),
    Unary(Unary, Box<Node>),
    Binary(Binary, Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Conditional(Box<Node>, Box<Node>, Box<Node>),
    /// An assignment, with the operator of a compound one such as `+=`.
    Assign(Option<Binary>, Variable, Box<Node>),
    /// `++` or `--`. `prefix` tells whether the new value is the result.
    Step {
        variable: Variable,
        delta: i64,
        prefix: bool,
    },
    Comma(Box<Node>, Box<Node>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Variable {
    name: String,
    subscript: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unary {
    Negate,
    Not,
    Complement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Power,
    ShiftLeft,
    ShiftRight,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
    BitAnd,
    BitXor,
    BitOr,
}

/// How deep variables may refer to expressions that refer to variables.
///
/// bash allows 1024 levels. Each level here costs stack, and an unoptimized build overflows
/// a 2 MiB thread stack before that; nothing real comes near either number.
const MAX_REFERENCE_DEPTH: u32 = 128;

/// How deep parentheses and unary operators may nest in one expression.
///
/// Each level costs about twenty stack frames of the parser, so the limit is far below what
/// the stack holds and far above what anyone writes.
const MAX_NESTING: u32 = 64;

impl Expr {
    /// Parses `text`. Empty or blank text is the expression `0`.
    ///
    /// # Errors
    ///
    /// Returns an error when `text` is not a valid expression.
    pub fn parse(text: &[u8]) -> Result<Self> {
        let mut parser = Parser {
            text,
            pos: 0,
            nesting: 0,
        };
        parser.skip_blanks();
        if parser.pos == text.len() {
            return Ok(Expr(Node::Number(0)));
        }
        let node = parser.comma()?;
        parser.skip_blanks();
        if parser.pos < text.len() {
            return Err(parser.error("syntax error in expression"));
        }
        Ok(Expr(node))
    }

    /// Evaluates the expression.
    ///
    /// # Errors
    ///
    /// Returns an error for a division by zero, a negative exponent, a variable whose value
    /// is not an expression, or what `env` refuses.
    pub fn eval(&self, env: &mut dyn Env) -> Result<i64> {
        eval(&self.0, env, 0)
    }

    /// The number the expression is, if it is a plain constant.
    #[must_use]
    pub fn as_constant(&self) -> Option<i64> {
        match self.0 {
            Node::Number(value) => Some(value),
            _ => None,
        }
    }
}

/// Parses and evaluates `text`.
///
/// # Errors
///
/// Returns an error when `text` is not a valid expression or cannot be evaluated.
pub fn eval_text(text: &[u8], env: &mut dyn Env) -> Result<i64> {
    eval_text_at(text, env, 0)
}

fn eval_text_at(text: &[u8], env: &mut dyn Env, depth: u32) -> Result<i64> {
    if let Some(value) = plain_decimal(text) {
        return Ok(value);
    }
    eval(&Expr::parse(text)?.0, env, depth)
}

/// The value of text that is nothing but decimal digits, which most variables hold.
fn plain_decimal(text: &[u8]) -> Option<i64> {
    let (negative, digits) = match text.split_first() {
        Some((b'-', digits)) => (true, digits),
        _ => (false, text),
    };
    if digits.is_empty() || digits.len() > 18 || digits[0] == b'0' && digits.len() > 1 {
        return None;
    }
    let mut value: i64 = 0;
    for &digit in digits {
        if !digit.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i64::from(digit - b'0');
    }
    Some(if negative { -value } else { value })
}

fn read(variable: &Variable, env: &mut dyn Env, depth: u32) -> Result<i64> {
    let text = env.get(&variable.name, variable.subscript.as_deref())?;
    value_of(text, env, depth)
}

/// Reads `variable`, which is to be assigned next. Returns its value, and the subscript to assign
/// with if it is an element.
fn read_to_update<'v>(
    variable: &'v Variable,
    env: &mut dyn Env,
    depth: u32,
) -> Result<(i64, Option<Cow<'v, [u8]>>)> {
    let Some(subscript) = &variable.subscript else {
        return Ok((read(variable, env, depth)?, None));
    };
    let element = env.get_to_update(&variable.name, subscript)?;
    let value = value_of(element.value, env, depth)?;
    Ok((value, Some(element.subscript)))
}

/// The value of a variable that holds `text`.
fn value_of(text: Option<Vec<u8>>, env: &mut dyn Env, depth: u32) -> Result<i64> {
    let Some(text) = text else {
        return Ok(0);
    };
    if depth >= MAX_REFERENCE_DEPTH {
        return Err(ArithError::new("expression recursion level exceeded"));
    }
    eval_text_at(&text, env, depth + 1)
}

fn eval(node: &Node, env: &mut dyn Env, depth: u32) -> Result<i64> {
    Ok(match node {
        Node::Number(value) => *value,
        Node::Variable(variable) => read(variable, env, depth)?,
        Node::Unary(operator, operand) => {
            let value = eval(operand, env, depth)?;
            match operator {
                Unary::Negate => value.wrapping_neg(),
                Unary::Not => i64::from(value == 0),
                Unary::Complement => !value,
            }
        }
        Node::Binary(operator, left, right) => {
            let left = eval(left, env, depth)?;
            let right = eval(right, env, depth)?;
            apply(*operator, left, right)?
        }
        Node::And(left, right) => {
            i64::from(eval(left, env, depth)? != 0 && eval(right, env, depth)? != 0)
        }
        Node::Or(left, right) => {
            i64::from(eval(left, env, depth)? != 0 || eval(right, env, depth)? != 0)
        }
        Node::Conditional(condition, then, otherwise) => {
            if eval(condition, env, depth)? != 0 {
                eval(then, env, depth)?
            } else {
                eval(otherwise, env, depth)?
            }
        }
        Node::Assign(operator, variable, value) => {
            if let Some(operator) = operator {
                let (current, subscript) = read_to_update(variable, env, depth)?;
                let value = apply(*operator, current, eval(value, env, depth)?)?;
                env.set(&variable.name, subscript.as_deref(), value)?;
                value
            } else {
                // The subscript comes after the value here, as in bash.
                let value = eval(value, env, depth)?;
                env.set(&variable.name, variable.subscript.as_deref(), value)?;
                value
            }
        }
        Node::Step {
            variable,
            delta,
            prefix,
        } => {
            let (old, subscript) = read_to_update(variable, env, depth)?;
            let new = old.wrapping_add(*delta);
            env.set(&variable.name, subscript.as_deref(), new)?;
            if *prefix { new } else { old }
        }
        Node::Comma(left, right) => {
            eval(left, env, depth)?;
            eval(right, env, depth)?
        }
    })
}

fn apply(operator: Binary, left: i64, right: i64) -> Result<i64> {
    // Shift counts wrap at the width of the type, as they do in C on this hardware.
    let shift = u32::try_from(right & 63).unwrap_or(0);
    Ok(match operator {
        Binary::Add => left.wrapping_add(right),
        Binary::Subtract => left.wrapping_sub(right),
        Binary::Multiply => left.wrapping_mul(right),
        Binary::Divide | Binary::Remainder if right == 0 => {
            return Err(ArithError::new("division by 0"));
        }
        Binary::Divide => left.wrapping_div(right),
        Binary::Remainder => left.wrapping_rem(right),
        Binary::Power => {
            if right < 0 {
                return Err(ArithError::new("exponent less than 0"));
            }
            let mut result: i64 = 1;
            let (mut base, mut exponent) = (left, right);
            while exponent > 0 {
                if exponent & 1 == 1 {
                    result = result.wrapping_mul(base);
                }
                base = base.wrapping_mul(base);
                exponent >>= 1;
            }
            result
        }
        Binary::ShiftLeft => left.wrapping_shl(shift),
        Binary::ShiftRight => left.wrapping_shr(shift),
        Binary::Less => i64::from(left < right),
        Binary::LessEqual => i64::from(left <= right),
        Binary::Greater => i64::from(left > right),
        Binary::GreaterEqual => i64::from(left >= right),
        Binary::Equal => i64::from(left == right),
        Binary::NotEqual => i64::from(left != right),
        Binary::BitAnd => left & right,
        Binary::BitXor => left ^ right,
        Binary::BitOr => left | right,
    })
}

struct Parser<'t> {
    text: &'t [u8],
    pos: usize,
    nesting: u32,
}

/// Binary operators by precedence level, loosest first.
const LEVELS: [&[(&[u8], Binary)]; 8] = [
    &[(b"|", Binary::BitOr)],
    &[(b"^", Binary::BitXor)],
    &[(b"&", Binary::BitAnd)],
    &[(b"==", Binary::Equal), (b"!=", Binary::NotEqual)],
    &[
        (b"<=", Binary::LessEqual),
        (b">=", Binary::GreaterEqual),
        (b"<", Binary::Less),
        (b">", Binary::Greater),
    ],
    &[(b"<<", Binary::ShiftLeft), (b">>", Binary::ShiftRight)],
    &[(b"+", Binary::Add), (b"-", Binary::Subtract)],
    &[
        (b"*", Binary::Multiply),
        (b"/", Binary::Divide),
        (b"%", Binary::Remainder),
    ],
];

/// The compound assignment operators, longest first.
const COMPOUND: [(&[u8], Binary); 10] = [
    (b"<<=", Binary::ShiftLeft),
    (b">>=", Binary::ShiftRight),
    (b"+=", Binary::Add),
    (b"-=", Binary::Subtract),
    (b"*=", Binary::Multiply),
    (b"/=", Binary::Divide),
    (b"%=", Binary::Remainder),
    (b"&=", Binary::BitAnd),
    (b"^=", Binary::BitXor),
    (b"|=", Binary::BitOr),
];

impl Parser<'_> {
    fn error(&self, message: &str) -> ArithError {
        let token = String::from_utf8_lossy(&self.text[self.pos.min(self.text.len())..]);
        ArithError::new(format!("{message} (error token is \"{token}\")"))
    }

    fn skip_blanks(&mut self) {
        while self.text.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
            self.pos += 1;
        }
    }

    fn rest(&self) -> &[u8] {
        &self.text[self.pos..]
    }

    /// Consumes `token` if it comes next.
    fn eat(&mut self, token: &[u8]) -> bool {
        self.skip_blanks();
        let found = self.rest().starts_with(token);
        if found {
            self.pos += token.len();
        }
        found
    }

    /// Consumes `token` if it comes next and is not the start of a longer operator.
    fn eat_operator(&mut self, token: &[u8]) -> bool {
        self.skip_blanks();
        let rest = self.rest();
        if !rest.starts_with(token) {
            return false;
        }
        let next = rest.get(token.len()).copied();
        let longer = match token {
            b"|" => matches!(next, Some(b'|' | b'=')),
            b"&" => matches!(next, Some(b'&' | b'=')),
            b"<" | b">" => next == Some(token[0]) || next == Some(b'='),
            b"*" => matches!(next, Some(b'*' | b'=')),
            b"+" | b"-" | b"/" | b"%" | b"^" | b"<<" | b">>" => next == Some(b'='),
            _ => false,
        };
        if !longer {
            self.pos += token.len();
        }
        !longer
    }

    /// Runs `parse` one level deeper, unless the expression is nested too deep already.
    fn nested(&mut self, parse: impl FnOnce(&mut Self) -> Result<Node>) -> Result<Node> {
        if self.nesting >= MAX_NESTING {
            return Err(self.error("expression nested too deep"));
        }
        self.nesting += 1;
        let node = parse(self);
        self.nesting -= 1;
        node
    }

    fn comma(&mut self) -> Result<Node> {
        let mut node = self.assignment()?;
        while self.eat(b",") {
            node = Node::Comma(Box::new(node), Box::new(self.assignment()?));
        }
        Ok(node)
    }

    fn assignment(&mut self) -> Result<Node> {
        let target = self.conditional()?;
        let Node::Variable(variable) = target else {
            return Ok(target);
        };
        self.skip_blanks();
        let operator = if self.rest().starts_with(b"=") && !self.rest().starts_with(b"==") {
            self.pos += 1;
            None
        } else if let Some(&(token, operator)) = COMPOUND
            .iter()
            .find(|(token, _)| self.rest().starts_with(token))
        {
            self.pos += token.len();
            Some(operator)
        } else {
            return Ok(Node::Variable(variable));
        };
        let value = self.nested(Self::assignment)?;
        Ok(Node::Assign(operator, variable, Box::new(value)))
    }

    fn conditional(&mut self) -> Result<Node> {
        let condition = self.or()?;
        if !self.eat(b"?") {
            return Ok(condition);
        }
        let then = self.nested(Self::comma)?;
        if !self.eat(b":") {
            return Err(self.error("`:' expected for conditional expression"));
        }
        let otherwise = self.nested(Self::assignment)?;
        Ok(Node::Conditional(
            Box::new(condition),
            Box::new(then),
            Box::new(otherwise),
        ))
    }

    fn or(&mut self) -> Result<Node> {
        let mut node = self.and()?;
        while self.eat(b"||") {
            node = Node::Or(Box::new(node), Box::new(self.and()?));
        }
        Ok(node)
    }

    fn and(&mut self) -> Result<Node> {
        let mut node = self.binary(0)?;
        while self.eat(b"&&") {
            node = Node::And(Box::new(node), Box::new(self.binary(0)?));
        }
        Ok(node)
    }

    fn binary(&mut self, level: usize) -> Result<Node> {
        let Some(operators) = LEVELS.get(level) else {
            return self.power();
        };
        let mut node = self.binary(level + 1)?;
        'operators: loop {
            for &(token, operator) in *operators {
                if self.eat_operator(token) {
                    let right = self.binary(level + 1)?;
                    node = Node::Binary(operator, Box::new(node), Box::new(right));
                    continue 'operators;
                }
            }
            return Ok(node);
        }
    }

    fn power(&mut self) -> Result<Node> {
        let base = self.unary()?;
        if self.eat(b"**") {
            // Right-associative: 2 ** 3 ** 2 is 2 ** 9.
            let exponent = self.nested(Self::power)?;
            return Ok(Node::Binary(
                Binary::Power,
                Box::new(base),
                Box::new(exponent),
            ));
        }
        Ok(base)
    }

    fn unary(&mut self) -> Result<Node> {
        self.skip_blanks();
        for (token, delta) in [(&b"++"[..], 1), (b"--", -1)] {
            if self.rest().starts_with(token) {
                let after = self.pos + 2;
                let name_follows = self.text[after..]
                    .iter()
                    .find(|byte| !byte.is_ascii_whitespace())
                    .is_some_and(|&byte| is_name_start(byte));
                // `--5` is two negations, and `++x` an increment.
                if name_follows {
                    self.pos = after;
                    let variable = self.variable()?;
                    return Ok(Node::Step {
                        variable,
                        delta,
                        prefix: true,
                    });
                }
            }
        }
        let operator = match self.rest().first() {
            Some(b'-') => Some(Unary::Negate),
            Some(b'!') => Some(Unary::Not),
            Some(b'~') => Some(Unary::Complement),
            Some(b'+') => None,
            _ => return self.postfix(),
        };
        self.pos += 1;
        let operand = self.nested(Self::unary)?;
        Ok(match operator {
            Some(operator) => Node::Unary(operator, Box::new(operand)),
            None => operand,
        })
    }

    fn postfix(&mut self) -> Result<Node> {
        let node = self.primary()?;
        let Node::Variable(variable) = node else {
            return Ok(node);
        };
        self.skip_blanks();
        for (token, delta) in [(&b"++"[..], 1), (b"--", -1)] {
            if self.rest().starts_with(token) {
                self.pos += 2;
                return Ok(Node::Step {
                    variable,
                    delta,
                    prefix: false,
                });
            }
        }
        Ok(Node::Variable(variable))
    }

    fn primary(&mut self) -> Result<Node> {
        self.skip_blanks();
        match self.rest().first().copied() {
            Some(b'(') => {
                self.pos += 1;
                let node = self.nested(Self::comma)?;
                if !self.eat(b")") {
                    return Err(self.error("missing `)'"));
                }
                Ok(node)
            }
            Some(byte) if byte.is_ascii_digit() => self.number(),
            Some(byte) if is_name_start(byte) => Ok(Node::Variable(self.variable()?)),
            _ => Err(self.error("syntax error: operand expected")),
        }
    }

    fn variable(&mut self) -> Result<Variable> {
        self.skip_blanks();
        let start = self.pos;
        while self
            .text
            .get(self.pos)
            .is_some_and(|&byte| is_name_char(byte))
        {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error("syntax error: operand expected"));
        }
        let name = String::from_utf8_lossy(&self.text[start..self.pos]).into_owned();
        let mut subscript = None;
        if self.text.get(self.pos) == Some(&b'[') {
            let open = self.pos + 1;
            let mut depth = 0_u32;
            let mut index = open;
            loop {
                match self.text.get(index) {
                    None => return Err(self.error("bad array subscript")),
                    Some(b'[') => depth += 1,
                    Some(b']') if depth == 0 => break,
                    Some(b']') => depth -= 1,
                    Some(_) => {}
                }
                index += 1;
            }
            subscript = Some(self.text[open..index].to_vec());
            self.pos = index + 1;
        }
        Ok(Variable { name, subscript })
    }

    fn number(&mut self) -> Result<Node> {
        let start = self.pos;
        while self
            .text
            .get(self.pos)
            .is_some_and(|&byte| byte.is_ascii_alphanumeric() || matches!(byte, b'#' | b'@' | b'_'))
        {
            self.pos += 1;
        }
        if let Some(value) = parse_number(&self.text[start..self.pos]) {
            return Ok(Node::Number(value));
        }
        self.pos = start;
        Err(self.error("value too great for base"))
    }
}

/// Reads a constant: decimal, `0` octal, `0x` hexadecimal or `base#digits`.
fn parse_number(token: &[u8]) -> Option<i64> {
    let (base, digits): (i64, &[u8]) =
        if let Some(position) = token.iter().position(|&byte| byte == b'#') {
            let base = std::str::from_utf8(&token[..position]).ok()?.parse().ok()?;
            (base, &token[position + 1..])
        } else if let Some(hex) = token
            .strip_prefix(b"0x")
            .or_else(|| token.strip_prefix(b"0X"))
        {
            (16, hex)
        } else if token.len() > 1 && token[0] == b'0' {
            (8, &token[1..])
        } else {
            (10, token)
        };
    if !(2..=64).contains(&base) || digits.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    for &digit in digits {
        let digit = match digit {
            b'0'..=b'9' => digit - b'0',
            b'a'..=b'z' => digit - b'a' + 10,
            // Above base 36 the upper-case letters are digits of their own.
            b'A'..=b'Z' if base > 36 => digit - b'A' + 36,
            b'A'..=b'Z' => digit - b'A' + 10,
            b'@' => 62,
            b'_' => 63,
            _ => return None,
        };
        if i64::from(digit) >= base {
            return None;
        }
        value = value.wrapping_mul(base).wrapping_add(i64::from(digit));
    }
    Some(value)
}

fn is_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_name_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}
