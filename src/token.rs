//! The token that allows to change something over the network.

use heapless::String;

/// Bytes of a token at the most.
pub const LONGEST: usize = 32;
/// Bytes of a token at the least: nothing slows down who tries them all.
pub const SHORTEST: usize = 8;

/// Empty while none is set.
pub type Token = String<LONGEST>;

/// Whether `text` can be a token, or is empty for none.
pub fn valid(text: &str) -> bool {
    text.is_empty() || (text.len() >= SHORTEST && fits(text))
}

fn fits(text: &str) -> bool {
    text.len() <= LONGEST && text.bytes().all(|b| b.is_ascii_graphic())
}

/// Whether a request with this `Authorization` may change something.
/// Without a token everybody may.
pub fn allows(token: &str, authorization: Option<&str>) -> bool {
    if token.is_empty() {
        return true;
    }
    let Some(given) = authorization.and_then(|a| a.strip_prefix("Bearer ")) else {
        return false;
    };
    // Takes the same time wherever they differ.
    let (token, given) = (token.as_bytes(), given.trim().as_bytes());
    let differences = token
        .iter()
        .enumerate()
        .fold(0, |d, (i, &b)| d | (b ^ given.get(i).copied().unwrap_or(0)));
    given.len() == token.len() && differences == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_may_without_a_token() {
        assert!(allows("", None));
        assert!(allows("", Some("Bearer whatever")));
    }

    #[test]
    fn only_the_token_itself() {
        assert!(allows("secret-12", Some("Bearer secret-12")));
        for wrong in [
            None,
            Some(""),
            Some("secret-12"),
            Some("Bearer "),
            Some("Bearer secret-1"),
            Some("Bearer secret-13"),
            Some("Bearer secret-123"),
            Some("Basic secret-12"),
        ] {
            assert!(!allows("secret-12", wrong), "{wrong:?}");
        }
    }

    #[test]
    fn what_can_be_a_token() {
        assert!(valid(""));
        assert!(valid("12345678"));
        assert!(valid(&"x".repeat(32)));
        for wrong in ["1234567", "1234 5678", "пароль-пароль", &"x".repeat(33)] {
            assert!(!valid(wrong), "{wrong}");
        }
    }
}
