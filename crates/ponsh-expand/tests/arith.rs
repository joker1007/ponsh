//! Arithmetic expressions, by example and against values computed another way.

use std::borrow::Cow;
use std::collections::HashMap;

use ponsh_expand::arith::{ArithError, Element, Env, Expr, eval_text};
use proptest::prelude::*;

#[derive(Default)]
struct Vars(HashMap<String, Vec<u8>>);

impl Vars {
    fn key(&mut self, name: &str, subscript: Option<&[u8]>) -> Result<String, ArithError> {
        Ok(match subscript {
            Some(subscript) => format!("{name}[{}]", eval_text(subscript, self)?),
            None => name.to_owned(),
        })
    }
}

impl Env for Vars {
    fn get(&mut self, name: &str, subscript: Option<&[u8]>) -> Result<Option<Vec<u8>>, ArithError> {
        let key = self.key(name, subscript)?;
        Ok(self.0.get(&key).cloned())
    }

    fn get_to_update<'s>(
        &mut self,
        name: &str,
        subscript: &'s [u8],
    ) -> Result<Element<'s>, ArithError> {
        let index = eval_text(subscript, self)?.to_string().into_bytes();
        Ok(Element {
            value: self.get(name, Some(&index))?,
            subscript: Cow::Owned(index),
        })
    }

    fn set(&mut self, name: &str, subscript: Option<&[u8]>, value: i64) -> Result<(), ArithError> {
        let key = self.key(name, subscript)?;
        self.0.insert(key, value.to_string().into_bytes());
        Ok(())
    }
}

fn eval(text: &str) -> Result<i64, String> {
    eval_text(text.as_bytes(), &mut Vars::default()).map_err(|error| error.to_string())
}

#[test]
fn expressions_evaluate_as_in_bash() {
    let cases: &[(&str, i64)] = &[
        ("", 0),
        ("  ", 0),
        ("1 + 2 * 3", 7),
        ("(1 + 2) * 3", 9),
        ("7 / 2", 3),
        ("-7 / 2", -3),
        ("-7 % 3", -1),
        ("2 ** 10", 1024),
        ("2 ** 3 ** 2", 512),
        ("-2 ** 2", 4),
        ("1 < 2", 1),
        ("2 <= 1", 0),
        ("1 == 1", 1),
        ("1 != 1", 0),
        ("1 && 0", 0),
        ("1 || 0", 1),
        ("!5", 0),
        ("!0", 1),
        ("~0", -1),
        ("6 & 3", 2),
        ("6 | 3", 7),
        ("6 ^ 3", 5),
        ("1 << 4", 16),
        ("256 >> 2", 64),
        ("1 ? 10 : 20", 10),
        ("0 ? 10 : 20", 20),
        ("0 ? 1 : 0 ? 2 : 3", 3),
        ("0", 0),
        ("010", 8),
        ("0x1f", 31),
        ("0X1F", 31),
        ("2#101", 5),
        ("16#ff", 255),
        ("64#_", 63),
        ("1, 2, 3", 3),
        ("- - 5", 5),
        ("--5", 5),
        ("+5", 5),
        ("9223372036854775807 + 1", i64::MIN),
        ("unset_variable + 1", 1),
        ("x = 5, x * 2", 10),
        ("x = 5, x += 2, x", 7),
        ("x = 5, x++ + x", 11),
        ("x = 5, ++x + x", 12),
        ("x = 5, x-- - --x", 2),
        ("x = y = 3, x + y", 6),
        ("a[1] = 4, a[0 + 1] * 2", 8),
        ("x = 7, x <<= 2, x", 28),
        ("a[i++] += 5, a[0] * 10 + i", 51),
        ("a[i++]++, a[0] * 10 + i", 11),
        ("--a[i++], a[0] * 10 + i", -9),
        ("a[i] += i = 2, a[0] * 10 + a[2]", 20),
        ("a[i] = i = 2, a[0] * 10 + a[2]", 2),
        ("1 || (x = 9), x", 0),
        ("0 && (x = 9), x", 0),
        ("1 ? 2 : (x = 9), x", 0),
    ];
    for &(text, expected) in cases {
        assert_eq!(eval(text), Ok(expected), "expression {text:?}");
    }
}

#[test]
fn a_variable_may_hold_an_expression() {
    let mut vars = Vars::default();
    vars.0.insert("x".into(), b"1 + 2".to_vec());
    vars.0.insert("y".into(), b"x * 2".to_vec());
    vars.0.insert("empty".into(), Vec::new());
    assert_eq!(eval_text(b"y", &mut vars), Ok(6));
    assert_eq!(eval_text(b"empty + 1", &mut vars), Ok(1));
}

#[test]
fn endless_reference_and_nesting_are_errors_and_not_stack_overflows() {
    let mut vars = Vars::default();
    vars.0.insert("x".into(), b"x".to_vec());
    let error = eval_text(b"x", &mut vars).expect_err("endless reference");
    assert!(error.to_string().contains("recursion"), "{error}");

    for text in [
        "(".repeat(100_000),
        "-".repeat(100_000),
        "1?".repeat(100_000),
    ] {
        let error = Expr::parse(text.as_bytes()).expect_err("deep nesting");
        assert!(error.to_string().contains("nested too deep"), "{error}");
    }
}

#[test]
fn invalid_expressions_are_errors() {
    for text in [
        "1 +", "1 / 0", "1 % 0", "2 ** -1", "(1", "1 2", "08", "1 ? 2", "3 = 4", "@", "0x", "a[1",
    ] {
        assert!(eval(text).is_err(), "expression {text:?} should fail");
    }
}

#[test]
fn a_constant_is_recognized() {
    assert_eq!(
        Expr::parse(b" 42 ").expect("a number").as_constant(),
        Some(42)
    );
    assert_eq!(Expr::parse(b"x").expect("a name").as_constant(), None);
}

/// An expression with its value, built bottom-up so the value is known independently.
fn expression() -> impl Strategy<Value = (String, i64)> {
    let leaf = (-1000_i64..1000).prop_map(|number| {
        let text = if number < 0 {
            format!("({number})")
        } else {
            number.to_string()
        };
        (text, number)
    });
    leaf.prop_recursive(5, 40, 2, |inner| {
        prop_oneof![
            (inner.clone(), inner.clone(), 0..10_usize).prop_map(|((a, x), (b, y), operator)| {
                let (symbol, value) = match operator {
                    0 => ("+", x.wrapping_add(y)),
                    1 => ("-", x.wrapping_sub(y)),
                    2 => ("*", x.wrapping_mul(y)),
                    3 => ("<", i64::from(x < y)),
                    4 => ("==", i64::from(x == y)),
                    5 => ("&", x & y),
                    6 => ("|", x | y),
                    7 => ("^", x ^ y),
                    8 => ("&&", i64::from(x != 0 && y != 0)),
                    _ => ("||", i64::from(x != 0 || y != 0)),
                };
                (format!("({a} {symbol} {b})"), value)
            }),
            (inner.clone(), inner.clone(), inner.clone()).prop_map(|((c, z), (a, x), (b, y))| {
                (format!("({c} ? {a} : {b})"), if z != 0 { x } else { y })
            }),
            inner
                .clone()
                .prop_map(|(a, x)| (format!("(-{a})"), x.wrapping_neg())),
            inner.prop_map(|(a, x)| (format!("(~{a})"), !x)),
        ]
    })
}

proptest! {
    #[test]
    fn generated_expressions_have_the_expected_value((text, expected) in expression()) {
        prop_assert_eq!(eval(&text), Ok(expected), "expression {}", text);
    }

    #[test]
    fn any_text_is_parsed_without_panicking(text in "\\PC{0,40}") {
        let _ = eval(&text);
    }
}
