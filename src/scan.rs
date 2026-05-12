use crate::{Error, FixedStr, ParseError, Result};

#[inline]
pub(crate) fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

pub(crate) fn json_object_after_marker<'a>(input: &'a [u8], marker: &[u8]) -> Result<&'a [u8]> {
    let marker_pos = find_bytes(input, marker).ok_or(ParseError::MissingField)?;
    let mut pos = marker_pos + marker.len();
    while pos < input.len() && input[pos] != b'{' {
        pos += 1;
    }
    if pos == input.len() {
        return Err(ParseError::ExpectedObject.into());
    }
    enclosed(input, pos, b'{', b'}')
}

pub(crate) fn json_object_field<'a>(object: &'a [u8], field: &[u8]) -> Result<Option<&'a [u8]>> {
    let Some(start) = field_value_start(object, field)? else {
        return Ok(None);
    };
    if object.get(start) != Some(&b'{') {
        return Err(ParseError::ExpectedObject.into());
    }
    Ok(Some(enclosed(object, start, b'{', b'}')?))
}

pub(crate) fn json_array_field<'a>(object: &'a [u8], field: &[u8]) -> Result<Option<&'a [u8]>> {
    let Some(start) = field_value_start(object, field)? else {
        return Ok(None);
    };
    if object.get(start) != Some(&b'[') {
        return Err(ParseError::ExpectedArray.into());
    }
    Ok(Some(enclosed(object, start, b'[', b']')?))
}

pub(crate) fn json_string_field_to_fixed<const N: usize>(
    object: &[u8],
    field: &[u8],
    out: &mut FixedStr<N>,
) -> Result<bool> {
    let Some(start) = field_value_start(object, field)? else {
        return Ok(false);
    };
    decode_json_string_at(object, start, out)?;
    Ok(true)
}

pub(crate) fn json_u64_field(object: &[u8], field: &[u8]) -> Result<Option<u64>> {
    let Some(mut pos) = field_value_start(object, field)? else {
        return Ok(None);
    };

    if object.get(pos) == Some(&b'"') {
        pos += 1;
        let start = pos;
        while pos < object.len() && object[pos].is_ascii_digit() {
            pos += 1;
        }
        if object.get(pos) != Some(&b'"') || pos == start {
            return Err(ParseError::ExpectedNumber.into());
        }
        return parse_u64_ascii(&object[start..pos]).map(Some);
    }

    let start = pos;
    while pos < object.len() && object[pos].is_ascii_digit() {
        pos += 1;
    }
    if pos == start {
        return Err(ParseError::ExpectedNumber.into());
    }
    parse_u64_ascii(&object[start..pos]).map(Some)
}

pub(crate) fn query_value_to_fixed<const N: usize>(
    query: &[u8],
    key: &[u8],
    out: &mut FixedStr<N>,
) -> Result<bool> {
    let mut pos = 0;
    while pos < query.len() {
        let pair_start = pos;
        while pos < query.len() && query[pos] != b'&' {
            pos += 1;
        }
        let pair = &query[pair_start..pos];
        if let Some(eq) = pair.iter().position(|&byte| byte == b'=')
            && &pair[..eq] == key
        {
            out.clear();
            percent_decode_to_fixed(&pair[eq + 1..], out)?;
            return Ok(true);
        }
        pos += usize::from(pos < query.len());
    }
    Ok(false)
}

pub(crate) fn percent_decode_to_fixed<const N: usize>(
    input: &[u8],
    out: &mut FixedStr<N>,
) -> Result<()> {
    let mut pos = 0;
    while pos < input.len() {
        match input[pos] {
            b'%' => {
                if pos + 2 >= input.len() {
                    return Err(ParseError::InvalidPercentEncoding.into());
                }
                let hi = hex(input[pos + 1]).ok_or(ParseError::InvalidPercentEncoding)?;
                let lo = hex(input[pos + 2]).ok_or(ParseError::InvalidPercentEncoding)?;
                out.push_byte((hi << 4) | lo)?;
                pos += 3;
            }
            b'+' => {
                out.push_byte(b' ')?;
                pos += 1;
            }
            byte => {
                out.push_byte(byte)?;
                pos += 1;
            }
        }
    }
    Ok(())
}

pub(crate) fn parse_u64_ascii(input: &[u8]) -> Result<u64> {
    let mut value = 0u64;
    if input.is_empty() {
        return Err(ParseError::ExpectedNumber.into());
    }
    for &byte in input {
        if !byte.is_ascii_digit() {
            return Err(ParseError::ExpectedNumber.into());
        }
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(u64::from(byte - b'0')))
            .ok_or(Error::InvalidState)?;
    }
    Ok(value)
}

pub(crate) struct JsonObjectIter<'a> {
    input: &'a [u8],
    pos: usize,
    done: bool,
}

impl<'a> JsonObjectIter<'a> {
    #[inline]
    pub(crate) fn new(array: &'a [u8]) -> Result<Self> {
        if array.first() != Some(&b'[') || array.last() != Some(&b']') {
            return Err(ParseError::ExpectedArray.into());
        }
        Ok(Self {
            input: array,
            pos: 1,
            done: false,
        })
    }

    pub(crate) fn next(&mut self) -> Result<Option<&'a [u8]>> {
        if self.done {
            return Ok(None);
        }

        self.pos = skip_ws(self.input, self.pos);
        while self.pos < self.input.len() && self.input[self.pos] == b',' {
            self.pos += 1;
            self.pos = skip_ws(self.input, self.pos);
        }

        match self.input.get(self.pos) {
            Some(b']') => {
                self.done = true;
                Ok(None)
            }
            Some(b'{') => {
                let object = enclosed(self.input, self.pos, b'{', b'}')?;
                self.pos += object.len();
                Ok(Some(object))
            }
            Some(_) => Err(ParseError::ExpectedObject.into()),
            None => Err(ParseError::UnclosedJson.into()),
        }
    }
}

fn field_value_start(object: &[u8], field: &[u8]) -> Result<Option<usize>> {
    if object.first() != Some(&b'{') {
        return Err(ParseError::ExpectedObject.into());
    }

    let mut pos = 0;
    let mut depth = 0usize;
    while pos < object.len() {
        match object[pos] {
            b'{' | b'[' => {
                depth += 1;
                pos += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                pos += 1;
            }
            b'"' => {
                let close = skip_json_string(object, pos)?;
                if depth == 1 && &object[pos + 1..close] == field {
                    let colon = skip_ws(object, close + 1);
                    if object.get(colon) == Some(&b':') {
                        return Ok(Some(skip_ws(object, colon + 1)));
                    }
                }
                pos = close + 1;
            }
            _ => pos += 1,
        }
    }

    Ok(None)
}

fn decode_json_string_at<const N: usize>(
    input: &[u8],
    start: usize,
    out: &mut FixedStr<N>,
) -> Result<()> {
    if input.get(start) != Some(&b'"') {
        return Err(ParseError::ExpectedString.into());
    }

    out.clear();
    let mut pos = start + 1;
    while pos < input.len() {
        match input[pos] {
            b'"' => return Ok(()),
            b'\\' => {
                pos += 1;
                let escaped = *input.get(pos).ok_or(ParseError::UnclosedJson)?;
                match escaped {
                    b'"' | b'\\' | b'/' => out.push_byte(escaped)?,
                    b'b' => out.push_byte(0x08)?,
                    b'f' => out.push_byte(0x0c)?,
                    b'n' => out.push_byte(b'\n')?,
                    b'r' => out.push_byte(b'\r')?,
                    b't' => out.push_byte(b'\t')?,
                    b'u' => {
                        if pos + 4 >= input.len() {
                            return Err(ParseError::InvalidEscape.into());
                        }
                        let code = unicode_escape(&input[pos + 1..pos + 5])?;
                        if code > 0x7f {
                            return Err(ParseError::InvalidEscape.into());
                        }
                        out.push_byte(code as u8)?;
                        pos += 4;
                    }
                    _ => return Err(ParseError::InvalidEscape.into()),
                }
                pos += 1;
            }
            byte => {
                out.push_byte(byte)?;
                pos += 1;
            }
        }
    }
    Err(ParseError::UnclosedJson.into())
}

fn enclosed(input: &[u8], start: usize, open: u8, close: u8) -> Result<&[u8]> {
    if input.get(start) != Some(&open) {
        return Err(match open {
            b'{' => ParseError::ExpectedObject,
            b'[' => ParseError::ExpectedArray,
            _ => ParseError::UnclosedJson,
        }
        .into());
    }

    let mut depth = 0usize;
    let mut pos = start;
    while pos < input.len() {
        match input[pos] {
            b'"' => pos = skip_json_string(input, pos)? + 1,
            byte if byte == open => {
                depth += 1;
                pos += 1;
            }
            byte if byte == close => {
                depth -= 1;
                pos += 1;
                if depth == 0 {
                    return Ok(&input[start..pos]);
                }
            }
            _ => pos += 1,
        }
    }
    Err(ParseError::UnclosedJson.into())
}

fn skip_json_string(input: &[u8], start: usize) -> Result<usize> {
    if input.get(start) != Some(&b'"') {
        return Err(ParseError::ExpectedString.into());
    }

    let mut pos = start + 1;
    while pos < input.len() {
        match input[pos] {
            b'\\' => pos += 2,
            b'"' => return Ok(pos),
            _ => pos += 1,
        }
    }
    Err(ParseError::UnclosedJson.into())
}

#[inline]
fn skip_ws(input: &[u8], mut pos: usize) -> usize {
    while pos < input.len() && input[pos].is_ascii_whitespace() {
        pos += 1;
    }
    pos
}

fn unicode_escape(input: &[u8]) -> Result<u16> {
    if input.len() != 4 {
        return Err(ParseError::InvalidEscape.into());
    }
    let mut value = 0u16;
    for &byte in input {
        value <<= 4;
        value |= u16::from(hex(byte).ok_or(ParseError::InvalidEscape)?);
    }
    Ok(value)
}

#[inline]
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_nested_object_after_marker() {
        let html = br#"before ytInitialPlayerResponse = {"a":{"b":"}"},"c":[1,2]}; after"#;
        let obj = json_object_after_marker(html, b"ytInitialPlayerResponse").unwrap();
        assert_eq!(obj, br#"{"a":{"b":"}"},"c":[1,2]}"#);
    }

    #[test]
    fn decodes_json_string_escapes() {
        let obj = br#"{"url":"https:\/\/x.test\/a\u0026b","n":7}"#;
        let mut out = FixedStr::<64>::new();
        assert!(json_string_field_to_fixed(obj, b"url", &mut out).unwrap());
        assert_eq!(out.as_str(), Ok("https://x.test/a&b"));
    }

    #[test]
    fn iterates_objects() {
        let mut iter = JsonObjectIter::new(br#"[{"a":1},{"b":"x"}]"#).unwrap();
        assert_eq!(iter.next().unwrap().unwrap(), br#"{"a":1}"#);
        assert_eq!(iter.next().unwrap().unwrap(), br#"{"b":"x"}"#);
        assert!(iter.next().unwrap().is_none());
    }

    #[test]
    fn decodes_query_value() {
        let mut out = FixedStr::<64>::new();
        assert!(
            query_value_to_fixed(b"url=https%3A%2F%2Fx.test%2Fa%3Fn%3D1", b"url", &mut out)
                .unwrap()
        );
        assert_eq!(out.as_str(), Ok("https://x.test/a?n=1"));
    }
}
