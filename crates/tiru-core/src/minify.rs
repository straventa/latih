use std::fmt;

/// The body ends inside a JSON string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnterminatedString;

impl fmt::Display for UnterminatedString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the body ends inside a JSON string")
    }
}

impl std::error::Error for UnterminatedString {}

/// Removes JSON whitespace outside strings and changes nothing else. Parsing
/// and writing the JSON again could change key order, numbers or escapes, and
/// so the signature.
pub fn minify(json: &[u8]) -> Result<Vec<u8>, UnterminatedString> {
    let mut out = Vec::with_capacity(json.len());
    let mut in_string = false;
    let mut escaped = false;
    for &b in json {
        if in_string {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else if !matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            in_string = b == b'"';
            out.push(b);
        }
    }
    if in_string {
        return Err(UnterminatedString);
    }
    Ok(out)
}
