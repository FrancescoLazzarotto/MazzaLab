//! The plain-text form of an OSC message: one line holding the address and
//! its arguments separated by spaces, as a person would type it in a
//! terminal or a show control system sends it as a string.
//!
//! ```text
//! /cue/3/start
//! /cue/3/name "Rain, loud"
//! /cue/3/preWait 2.5
//! ```
//!
//! An argument that reads as a whole number is an integer, one that reads as
//! a number with a fraction is a float, `true` and `false` are booleans, and
//! anything else is a string; double quotes keep spaces in a string and
//! make a number into one.

use rosc::{OscMessage, OscType};

/// Reads one line of plain text as an OSC message; `None` for an empty line
/// or one that does not start with an address.
pub fn parse_text(line: &str) -> Option<OscMessage> {
    let mut tokens = tokens(line.trim());
    let (address, quoted) = tokens.next()?;
    if quoted || !address.starts_with('/') {
        return None;
    }
    let args = tokens
        .map(|(token, quoted)| {
            if quoted {
                OscType::String(token)
            } else if let Ok(number) = token.parse::<i32>() {
                OscType::Int(number)
            } else if let Ok(number) = token.parse::<f32>() {
                OscType::Float(number)
            } else if token == "true" || token == "false" {
                OscType::Bool(token == "true")
            } else {
                OscType::String(token)
            }
        })
        .collect();
    Some(OscMessage {
        addr: address,
        args,
    })
}

/// The words of a line, each with whether it was in quotes.
fn tokens(line: &str) -> impl Iterator<Item = (String, bool)> + '_ {
    let mut chars = line.chars().peekable();
    std::iter::from_fn(move || {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let first = *chars.peek()?;
        let mut word = String::new();
        if first == '"' {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some(escaped) => word.push(escaped),
                        None => break,
                    },
                    other => word.push(other),
                }
            }
            return Some((word, true));
        }
        while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
            word.push(c);
        }
        Some((word, false))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_alone_is_a_message_without_arguments() {
        let message = parse_text("  /go  ").unwrap();
        assert_eq!(message.addr, "/go");
        assert!(message.args.is_empty());
    }

    #[test]
    fn arguments_take_the_type_they_look_like() {
        let message = parse_text(r#"/x 3 2.5 true word "quoted words" "7""#).unwrap();
        assert_eq!(
            message.args,
            vec![
                OscType::Int(3),
                OscType::Float(2.5),
                OscType::Bool(true),
                OscType::String("word".into()),
                OscType::String("quoted words".into()),
                OscType::String("7".into()),
            ]
        );
    }

    #[test]
    fn quotes_can_hold_an_escaped_quote_and_an_open_one_runs_to_the_end() {
        let message = parse_text(r#"/x "say \"hi\"" "unfinished"#).unwrap();
        assert_eq!(
            message.args,
            vec![
                OscType::String("say \"hi\"".into()),
                OscType::String("unfinished".into())
            ]
        );
    }

    #[test]
    fn what_is_not_an_address_is_not_a_message() {
        assert!(parse_text("").is_none());
        assert!(parse_text("   ").is_none());
        assert!(parse_text("go").is_none());
        assert!(parse_text("\"/go\"").is_none());
    }
}
