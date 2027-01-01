//! The `printf` builtin.

use ponsh_pattern::Charset;

use super::{print_added, printed, usage};
use crate::escape::{self, Dialect};
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, char_count, char_len, chars, lossy};

/// The flags, width and precision of one conversion.
#[derive(Debug, Default, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag for each flag character of printf"
)]
struct Spec {
    left: bool,
    zero: bool,
    plus: bool,
    space: bool,
    alternate: bool,
    width: usize,
    precision: Option<usize>,
}

/// The widest field and the longest run of zeros that a conversion makes. C allows up to
/// `INT_MAX`; this is far more than any output needs and still cannot exhaust memory.
const MAX_FIELD: usize = 1 << 24;

/// The most digits after the point that Rust's formatting takes.
const MAX_FLOAT_PRECISION: usize = u16::MAX as usize;

/// Puts zeros in front of `digits` until there are `precision` of them.
fn zero_filled(digits: &str, precision: Option<usize>) -> String {
    if precision == Some(0) && digits == "0" {
        // As in C, zero with no digits asked for is no digits at all.
        return String::new();
    }
    let zeros = precision
        .unwrap_or(1)
        .min(MAX_FIELD)
        .saturating_sub(digits.len());
    format!("{}{digits}", "0".repeat(zeros))
}

/// Appends `body` padded to the width of `spec`. `sign_length` is how many bytes at the
/// start of `body` stay in front of zero padding.
fn pad(out: &mut Bytes, body: &[u8], spec: Spec, sign_length: usize, zero_allowed: bool) {
    let length = body.len();
    let fill = spec.width.min(MAX_FIELD).saturating_sub(length);
    if spec.left {
        out.extend_from_slice(body);
        out.resize(out.len() + fill, b' ');
    } else if spec.zero && zero_allowed {
        out.extend_from_slice(&body[..sign_length]);
        out.resize(out.len() + fill, b'0');
        out.extend_from_slice(&body[sign_length..]);
    } else {
        out.resize(out.len() + fill, b' ');
        out.extend_from_slice(body);
    }
}

/// The sign to put in front of a number that is not negative.
fn positive_sign(spec: Spec) -> &'static str {
    if spec.plus {
        "+"
    } else if spec.space {
        " "
    } else {
        ""
    }
}

/// Reads an integer argument the way `printf` does: decimal, octal with a leading zero,
/// hexadecimal with `0x`, or a quote followed by a character, which stands for its code.
fn integer(text: &[u8], charset: Charset) -> Result<i64, i64> {
    if let [b'\'' | b'"', rest @ ..] = text {
        let Some(&first) = rest.first() else {
            return Ok(0);
        };
        let character = std::str::from_utf8(&rest[..char_len(rest, charset)])
            .ok()
            .and_then(|text| text.chars().next());
        return Ok(character.map_or(i64::from(first), |character| {
            i64::from(u32::from(character))
        }));
    }
    let text = lossy(text);
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (radix, digits) = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (16, hex)
    } else if digits.len() > 1 && digits.starts_with('0') {
        (8, &digits[1..])
    } else {
        (10, digits)
    };
    let valid = digits
        .chars()
        .take_while(|digit| digit.is_digit(radix))
        .count();
    // A value that does not fit wraps, as the unsigned conversions expect.
    let magnitude = u64::from_str_radix(&digits[..valid], radix).unwrap_or(if valid == 0 {
        0
    } else {
        u64::MAX
    });
    #[expect(
        clippy::cast_possible_wrap,
        reason = "unsigned arguments above i64::MAX keep their bits"
    )]
    let value = if negative {
        (magnitude as i64).wrapping_neg()
    } else {
        magnitude as i64
    };
    if valid == digits.len() && valid > 0 {
        Ok(value)
    } else {
        Err(value)
    }
}

fn float(text: &[u8], charset: Charset) -> Result<f64, f64> {
    // After a quote each byte counts, also one that is not text.
    if !matches!(text, [b'\'' | b'"', ..]) {
        let text = lossy(text);
        let text = text.trim();
        if text.is_empty() {
            return Ok(0.0);
        }
        if let Ok(value) = text.parse::<f64>() {
            return Ok(value);
        }
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "printf converts integers to floating point this way"
    )]
    integer(text, charset)
        .map(|value| value as f64)
        .map_err(|value| value as f64)
}

/// Formats `value` as C's `%e` does.
fn exponential(value: f64, precision: usize, upper: bool) -> String {
    let text = format!("{value:.precision$e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let sign = if exponent < 0 { '-' } else { '+' };
    let letter = if upper { 'E' } else { 'e' };
    format!("{mantissa}{letter}{sign}{:02}", exponent.abs())
}

/// Formats `value` as C's `%g` does.
fn general(value: f64, spec: Spec, upper: bool) -> String {
    let precision = match spec.precision {
        Some(0) => 1,
        Some(precision) => precision.min(MAX_FLOAT_PRECISION),
        None => 6,
    };
    if value == 0.0 || !value.is_finite() {
        return format!("{value}");
    }
    let exponent: i32 = format!("{value:.*e}", precision - 1)
        .split_once('e')
        .and_then(|(_, exponent)| exponent.parse().ok())
        .unwrap_or(0);
    let limit = i32::try_from(precision).unwrap_or(i32::MAX);
    let text = if exponent < -4 || exponent >= limit {
        exponential(value, precision - 1, upper)
    } else {
        let decimals = usize::try_from(limit - 1 - exponent).unwrap_or(0);
        format!("{value:.decimals$}")
    };
    if spec.alternate || !text.contains('.') {
        return text;
    }
    // Zeros at the end of the fraction are dropped, and the point with them.
    let (number, exponent) = match text.find(['e', 'E']) {
        Some(at) => text.split_at(at),
        None => (text.as_str(), ""),
    };
    let number = number.trim_end_matches('0').trim_end_matches('.');
    format!("{number}{exponent}")
}

/// One pass over the format.
struct Formatter<'a> {
    shell: &'a Shell,
    charset: Charset,
    args: std::slice::Iter<'a, Bytes>,
    out: Bytes,
    /// Whether an argument was not a valid number.
    failed: bool,
    /// Whether `\c` in a `%b` argument ended the output.
    stopped: bool,
    /// Whether any conversion took an argument.
    consumed: bool,
}

impl Formatter<'_> {
    fn next(&mut self) -> &[u8] {
        match self.args.next() {
            Some(arg) => {
                self.consumed = true;
                arg
            }
            None => b"",
        }
    }

    fn next_integer(&mut self) -> i64 {
        let text = self.next().to_vec();
        match integer(&text, self.charset) {
            Ok(value) => value,
            Err(value) => {
                self.shell
                    .report(format_args!("printf: {}: invalid number", lossy(&text)));
                self.failed = true;
                value
            }
        }
    }

    fn next_float(&mut self) -> f64 {
        let text = self.next().to_vec();
        match float(&text, self.charset) {
            Ok(value) => value,
            Err(value) => {
                self.shell
                    .report(format_args!("printf: {}: invalid number", lossy(&text)));
                self.failed = true;
                value
            }
        }
    }

    /// Reads a width or precision: digits, or `*` for the next argument.
    fn number(&mut self, format: &[u8], pos: &mut usize) -> Option<i64> {
        if format.get(*pos) == Some(&b'*') {
            *pos += 1;
            return Some(self.next_integer());
        }
        let start = *pos;
        while format.get(*pos).is_some_and(u8::is_ascii_digit) {
            *pos += 1;
        }
        (*pos > start).then(|| lossy(&format[start..*pos]).parse().unwrap_or(0))
    }

    /// Formats `%(format)T`: a time, written the way `strftime` does. `pos` is at the
    /// parenthesis. The argument is the seconds since the epoch; none or -1 is now, and -2
    /// is when the shell started.
    fn time(&mut self, format: &[u8], pos: &mut usize, spec: Spec) -> bool {
        let start = *pos + 1;
        let Some(length) = format[start..].iter().position(|&byte| byte == b')') else {
            return false;
        };
        if format.get(start + length + 1) != Some(&b'T') {
            return false;
        }
        *pos = start + length + 2;
        let now = || {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            i64::try_from(now.unwrap_or_default().as_secs()).unwrap_or(i64::MAX)
        };
        let seconds = match self.args.len() {
            0 => -1,
            _ => self.next_integer(),
        };
        let seconds = match seconds {
            -1 => now(),
            -2 => now().saturating_sub(self.shell.seconds_running()),
            seconds => seconds,
        };
        // An empty format stands for the one of the locale's date and time.
        let wanted = match &format[start..start + length] {
            [] => b"%X".as_slice(),
            wanted => wanted,
        };
        let text = std::ffi::CString::new(wanted)
            .ok()
            .and_then(|wanted| ponsh_sys::format_time(&wanted, seconds))
            .unwrap_or_default();
        let text = match spec.precision {
            Some(precision) => &text[..text.len().min(precision)],
            None => &text,
        };
        pad(&mut self.out, text, spec, 0, false);
        true
    }

    /// Formats one conversion; `pos` is just past the percent sign. Returns false if the
    /// format ends inside the conversion.
    #[expect(clippy::too_many_lines, reason = "one arm for each conversion")]
    fn conversion(&mut self, format: &[u8], pos: &mut usize) -> bool {
        let mut spec = Spec::default();
        while let Some(flag) = format.get(*pos) {
            match flag {
                b'-' => spec.left = true,
                b'0' => spec.zero = true,
                b'+' => spec.plus = true,
                b' ' => spec.space = true,
                b'#' => spec.alternate = true,
                _ => break,
            }
            *pos += 1;
        }
        if let Some(width) = self.number(format, pos) {
            spec.left |= width < 0;
            spec.width = usize::try_from(width.unsigned_abs()).unwrap_or(0);
        }
        if format.get(*pos) == Some(&b'.') {
            *pos += 1;
            let precision = self.number(format, pos).unwrap_or(0);
            spec.precision = usize::try_from(precision).ok();
        }
        // With an `l`, the width and the precision of a text are in characters and not in bytes.
        let mut wide = false;
        while let Some(&size) = format.get(*pos).filter(|byte| b"hlLjzt".contains(byte)) {
            wide |= size == b'l';
            *pos += 1;
        }
        if format.get(*pos) == Some(&b'(') {
            return self.time(format, pos, spec);
        }
        let Some(&conversion) = format.get(*pos) else {
            return false;
        };
        *pos += 1;
        let charset = self.charset;
        let most = spec.precision.unwrap_or(usize::MAX);
        let truncated = |text: &[u8]| text[..text.len().min(most)].to_vec();
        match conversion {
            b'%' => self.out.push(b'%'),
            b's' | b'c' if wide => {
                let most = if conversion == b'c' { 1 } else { most };
                let text = chars(self.next(), charset).take(most);
                let text = text.collect::<Vec<&[u8]>>().concat();
                // What is padded is a number of bytes.
                spec.width += text.len() - char_count(&text, charset);
                pad(&mut self.out, &text, spec, 0, false);
            }
            b's' => {
                let text = truncated(self.next());
                pad(&mut self.out, &text, spec, 0, false);
            }
            b'b' => {
                let (text, stopped) = escape::unescape(self.next(), Dialect::Echo, charset);
                pad(&mut self.out, &truncated(&text), spec, 0, false);
                self.stopped = stopped;
            }
            b'q' => {
                let text = escape::quote_backslash(self.next(), charset);
                pad(&mut self.out, &text, spec, 0, false);
            }
            b'c' => {
                let text = self.next();
                let text = text[..text.len().min(1)].to_vec();
                pad(&mut self.out, &text, spec, 0, false);
            }
            b'd' | b'i' => {
                let value = self.next_integer();
                let sign = if value < 0 { "-" } else { positive_sign(spec) };
                let digits = value.unsigned_abs().to_string();
                let digits = zero_filled(&digits, spec.precision);
                let body = format!("{sign}{digits}");
                pad(
                    &mut self.out,
                    body.as_bytes(),
                    spec,
                    sign.len(),
                    spec.precision.is_none(),
                );
            }
            b'u' | b'o' | b'x' | b'X' => {
                #[expect(
                    clippy::cast_sign_loss,
                    reason = "the unsigned conversions show the bits of a negative argument"
                )]
                let value = self.next_integer() as u64;
                let (prefix, digits) = match conversion {
                    b'u' => ("", value.to_string()),
                    b'o' => (
                        if spec.alternate && value != 0 {
                            "0"
                        } else {
                            ""
                        },
                        format!("{value:o}"),
                    ),
                    b'x' => (
                        if spec.alternate && value != 0 {
                            "0x"
                        } else {
                            ""
                        },
                        format!("{value:x}"),
                    ),
                    _ => (
                        if spec.alternate && value != 0 {
                            "0X"
                        } else {
                            ""
                        },
                        format!("{value:X}"),
                    ),
                };
                let digits = zero_filled(&digits, spec.precision);
                let body = format!("{prefix}{digits}");
                pad(
                    &mut self.out,
                    body.as_bytes(),
                    spec,
                    prefix.len(),
                    spec.precision.is_none(),
                );
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => {
                let value = self.next_float();
                let sign = if value.is_sign_negative() {
                    "-"
                } else {
                    positive_sign(spec)
                };
                let magnitude = value.abs();
                let upper = conversion.is_ascii_uppercase();
                let wanted = spec.precision.unwrap_or(6).min(MAX_FIELD);
                let precision = wanted.min(MAX_FLOAT_PRECISION);
                let digits = match conversion {
                    // Digits beyond what the formatter takes are zeros anyway.
                    b'f' | b'F' => {
                        format!("{magnitude:.precision$}{}", "0".repeat(wanted - precision))
                    }
                    b'e' | b'E' => exponential(magnitude, precision, upper),
                    _ => general(magnitude, spec, upper),
                };
                let body = format!("{sign}{digits}");
                pad(
                    &mut self.out,
                    body.as_bytes(),
                    spec,
                    sign.len(),
                    magnitude.is_finite(),
                );
            }
            other => {
                self.shell.report(format_args!(
                    "printf: %{}: invalid format character",
                    char::from(other)
                ));
                self.failed = true;
            }
        }
        true
    }

    /// Writes the format once, taking arguments as its conversions ask for them.
    fn pass(&mut self, format: &[u8]) {
        let mut pos = 0;
        while pos < format.len() && !self.stopped {
            let next = format[pos..]
                .iter()
                .position(|&byte| byte == b'%')
                .map_or(format.len(), |at| pos + at);
            if next > pos {
                let (text, _) = escape::unescape(&format[pos..next], Dialect::Format, self.charset);
                self.out.extend_from_slice(&text);
            }
            pos = next;
            if pos < format.len() {
                pos += 1;
                if !self.conversion(format, &mut pos) {
                    self.shell
                        .report(format_args!("printf: missing format character"));
                    self.failed = true;
                }
            }
        }
    }
}

pub(super) fn printf(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = &args[1..];
    let mut variable = None;
    if let [flag, name, rest @ ..] = operands
        && flag == b"-v"
    {
        variable = Some(lossy(name).into_owned());
        operands = rest;
    }
    if let [first, rest @ ..] = operands
        && first == b"--"
    {
        operands = rest;
    }
    let Some((format, values)) = operands.split_first() else {
        return usage(shell, args, "usage: printf [-v var] format [arguments]");
    };
    let out = if variable.is_some() {
        Bytes::new()
    } else {
        printed(shell)
    };
    let mut formatter = Formatter {
        shell,
        charset: shell.vars.charset(),
        args: values.iter(),
        out,
        failed: false,
        stopped: false,
        consumed: false,
    };
    // The format is used again for as long as it takes arguments and some are left.
    loop {
        formatter.consumed = false;
        formatter.pass(format);
        if formatter.stopped || !formatter.consumed || formatter.args.len() == 0 {
            break;
        }
    }
    let (out, failed) = (formatter.out, formatter.failed);
    let status = match variable {
        Some(target) => {
            // The variable may be an array element: `name[subscript]`.
            let element = target
                .strip_suffix(']')
                .and_then(|target| target.split_once('['));
            let done = match element {
                Some((name, subscript)) => {
                    shell.assign_or_report(name, Some(subscript.as_bytes()), out)?
                }
                None => shell.assign_or_report(&target, None, out)?,
            };
            i32::from(!done)
        }
        None => print_added(shell, out),
    };
    Ok(status.max(i32::from(failed)))
}
