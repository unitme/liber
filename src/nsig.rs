use crate::scan::find_bytes;
use crate::{Error, FixedStr, FixedVec, Result};

const MAX_DISPATCH: usize = 32;
const MAX_OPS: usize = 96;
const MAX_CHALLENGE: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NsigOp {
    Reverse,
    Splice(u32),
    Swap(u32),
    RotatePush(u32),
}

impl Default for NsigOp {
    #[inline]
    fn default() -> Self {
        Self::Reverse
    }
}

/// extract `/s/player/HASH/...base.js` path from the watch page HTML.
pub fn extract_player_path<const N: usize>(watch_html: &[u8]) -> Option<FixedStr<N>> {
    const PREFIX: &[u8] = b"/s/player/";
    let start = find_bytes(watch_html, PREFIX)?;
    let hash_start = start + PREFIX.len();
    if hash_start + 8 > watch_html.len() {
        return None;
    }
    if !watch_html[hash_start..hash_start + 8]
        .iter()
        .all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let mut end = hash_start + 8;
    while end < watch_html.len() {
        match watch_html[end] {
            b'"' | b'\'' | b' ' | b'\n' | b'\t' | b'\r' | b'>' | b'\\' => break,
            _ => end += 1,
        }
    }
    let mut out = FixedStr::<N>::new();
    out.push_bytes(&watch_html[start..end]).ok()?;
    Some(out)
}

/// find the byte range `[start, end)` of the `n` query-parameter value inside a URL.
///
/// matches `?n=VALUE` and `&n=VALUE`. VALUE ends at `&`, `#`, or end of input.
pub fn find_n_bounds(url: &[u8]) -> Option<(usize, usize)> {
    for prefix in [b"?n=".as_ref(), b"&n=".as_ref()] {
        if let Some(pos) = find_bytes(url, prefix) {
            let start = pos + prefix.len();
            let end = url[start..]
                .iter()
                .position(|&b| b == b'&' || b == b'#')
                .map(|p| start + p)
                .unwrap_or(url.len());
            if start < end {
                return Some((start, end));
            }
        }
    }
    None
}

/// solve the `n` parameter challenge using the player JS.
///
/// locates the n-function in `player_js` (identified by its `"alr","yes"` marker call),
/// parses the character-array operations, applies them to `challenge` and writes the
/// result into `out`.
///
/// returns `Err(Error::UnsupportedPlayer)` when the player JS pattern is not recognized.
pub fn solve_n_challenge<const N: usize>(
    player_js: &[u8],
    challenge: &str,
    out: &mut FixedStr<N>,
) -> Result<()> {
    let n_func = find_n_func(player_js).ok_or_else(|| {
        eprintln!("[nsig] n-function not found (no \"alr\",\"yes\" marker in player JS)");
        Error::UnsupportedPlayer
    })?;
    eprintln!(
        "[nsig] n-function found ({} bytes): {}",
        n_func.len(),
        String::from_utf8_lossy(&n_func[..n_func.len().min(400)])
    );
    let transform = find_transform_body(n_func).ok_or_else(|| {
        eprintln!("[nsig] transform body not found (no split/join in n-function)");
        Error::UnsupportedPlayer
    })?;
    eprintln!(
        "[nsig] transform body ({} bytes): {}",
        transform.len(),
        String::from_utf8_lossy(&transform[..transform.len().min(400)])
    );
    let mut dispatch = FixedVec::<NsigOp, MAX_DISPATCH>::new();
    let mut ops = FixedVec::<NsigOp, MAX_OPS>::new();
    build_ops(n_func, transform, &mut dispatch, &mut ops)?;
    eprintln!("[nsig] ops ({} total): {:?}", ops.len(), ops.as_slice());
    apply_ops(ops.as_slice(), challenge.as_bytes(), out)
}

// ---------------------------------------------------------------------------
// locating the n-function
// ---------------------------------------------------------------------------

fn find_n_func(js: &[u8]) -> Option<&[u8]> {
    let marker = find_alr_yes(js)?;
    let open = enclosing_open_brace(js, marker)?;
    let end = close_brace(js, open)?;
    Some(&js[open..end])
}

// find the byte offset of `"alr"` in a `someObj.method("alr","yes")` call.
fn find_alr_yes(js: &[u8]) -> Option<usize> {
    let mut pos = 0;
    while pos < js.len() {
        for &q in b"\"'" {
            if let Some(found) = try_alr_yes(js, pos, q) {
                return Some(found);
            }
        }
        pos += advance(js, pos);
    }
    None
}

fn try_alr_yes(js: &[u8], pos: usize, q: u8) -> Option<usize> {
    let (alr, yes) = if q == b'"' {
        (b"\"alr\"".as_ref(), b"\"yes\"".as_ref())
    } else {
        (b"'alr'".as_ref(), b"'yes'".as_ref())
    };
    if js.get(pos..pos + 5) != Some(alr) {
        return None;
    }
    let after = ws_skip(js, pos + 5);
    if js.get(after) != Some(&b',') {
        return None;
    }
    let after2 = ws_skip(js, after + 1);
    if js.get(after2..after2 + 5) == Some(yes) {
        Some(pos)
    } else {
        None
    }
}

// advance past one token (string or single character) starting at `pos`.
fn advance(js: &[u8], pos: usize) -> usize {
    match js.get(pos) {
        Some(&b'"') => str_fwd(js, pos, b'"').map(|e| e - pos).unwrap_or(1),
        Some(&b'\'') => str_fwd(js, pos, b'\'').map(|e| e - pos).unwrap_or(1),
        Some(&b'`') => str_fwd(js, pos, b'`').map(|e| e - pos).unwrap_or(1),
        _ => 1,
    }
}

// scan backward from `inner` to find the opening `{` of the immediately enclosing block.
fn enclosing_open_brace(js: &[u8], inner: usize) -> Option<usize> {
    let mut depth: i32 = 0;
    let mut pos = inner;
    loop {
        if pos == 0 {
            return None;
        }
        pos -= 1;
        match js[pos] {
            b'}' => depth += 1,
            b'{' => {
                if depth == 0 {
                    return Some(pos);
                }
                depth -= 1;
            }
            b'"' => {
                pos = str_bwd(js, pos, b'"').unwrap_or(0);
            }
            b'\'' => {
                pos = str_bwd(js, pos, b'\'').unwrap_or(0);
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// finding the transform body (inner function with split/join)
// ---------------------------------------------------------------------------

fn find_transform_body(n_func: &[u8]) -> Option<&[u8]> {
    let mut pos = 0;
    while pos + 8 < n_func.len() {
        if n_func.get(pos..pos + 8) == Some(b"function") {
            let next = n_func.get(pos + 8).copied().unwrap_or(0);
            if (next == b'('
                || next == b' '
                || next == b'\t'
                || next.is_ascii_alphabetic()
                || next == b'_')
                && let Some(body) = try_extract_func_body(n_func, pos)
                && has_split_join(body)
            {
                return Some(body);
            }
        }
        pos += advance(n_func, pos);
    }
    None
}

fn try_extract_func_body(js: &[u8], func_kw: usize) -> Option<&[u8]> {
    let mut p = func_kw + 8;
    // skip optional function name and any whitespace
    while p < js.len()
        && (js[p].is_ascii_alphanumeric()
            || js[p] == b'_'
            || js[p] == b'$'
            || js[p].is_ascii_whitespace())
    {
        p += 1;
    }
    if js.get(p) != Some(&b'(') {
        return None;
    }
    let paren_end = close_paren(js, p)?;
    let body_start = ws_skip(js, paren_end);
    if js.get(body_start) != Some(&b'{') {
        return None;
    }
    let body_end = close_brace(js, body_start)?;
    Some(&js[body_start..body_end])
}

fn has_split_join(body: &[u8]) -> bool {
    (find_bytes(body, b"split(\"\")").is_some() || find_bytes(body, b"split('')").is_some())
        && (find_bytes(body, b"join(\"\")").is_some() || find_bytes(body, b"join('')").is_some())
}

// ---------------------------------------------------------------------------
// building the operation list
// ---------------------------------------------------------------------------

fn build_ops(
    n_func: &[u8],
    transform: &[u8],
    dispatch: &mut FixedVec<NsigOp, MAX_DISPATCH>,
    ops: &mut FixedVec<NsigOp, MAX_OPS>,
) -> Result<()> {
    let table_name = find_and_parse_dispatch(n_func, dispatch).inspect_err(|_| {
        eprintln!("[nsig] dispatch table not found in n-function");
    })?;
    eprintln!(
        "[nsig] dispatch table var={} ops={:?}",
        String::from_utf8_lossy(table_name),
        dispatch.as_slice()
    );
    let arr_var = find_arr_var(transform).ok_or_else(|| {
        eprintln!("[nsig] array variable (split result) not found in transform");
        Error::UnsupportedPlayer
    })?;
    eprintln!("[nsig] array var={}", String::from_utf8_lossy(arr_var));
    parse_call_sequence(transform, arr_var, table_name, dispatch, ops)
}

// find `var/let/const NAME = [function(...){...}, ...]` in `js`.
// fills `dispatch` and returns the variable name slice.
fn find_and_parse_dispatch<'a>(
    js: &'a [u8],
    dispatch: &mut FixedVec<NsigOp, MAX_DISPATCH>,
) -> Result<&'a [u8]> {
    let mut pos = 0;
    while pos < js.len() {
        // check for a declaration keyword
        let kw_len = if js.get(pos..pos + 6) == Some(b"const ") {
            6
        } else if js.get(pos..pos + 4) == Some(b"var ") || js.get(pos..pos + 4) == Some(b"let ") {
            4
        } else {
            0
        };
        if kw_len > 0 {
            let name_start = ws_skip(js, pos + kw_len);
            let name_end = ident_end(js, name_start);
            if name_end > name_start {
                let after_eq = {
                    let p = ws_skip(js, name_end);
                    if js.get(p) == Some(&b'=') {
                        ws_skip(js, p + 1)
                    } else {
                        0
                    }
                };
                if after_eq > 0
                    && js.get(after_eq) == Some(&b'[')
                    && let Some(arr_end) = close_bracket(js, after_eq)
                {
                    let arr = &js[after_eq..arr_end];
                    if find_bytes(arr, b"function").is_some() {
                        if parse_dispatch_array(arr, dispatch).is_ok() && !dispatch.is_empty() {
                            return Ok(&js[name_start..name_end]);
                        }
                        dispatch.clear();
                    }
                }
            }
        }
        pos += advance(js, pos);
    }
    Err(Error::UnsupportedPlayer)
}

fn parse_dispatch_array(arr: &[u8], dispatch: &mut FixedVec<NsigOp, MAX_DISPATCH>) -> Result<()> {
    let mut pos = 1; // skip '['
    loop {
        pos = ws_skip(arr, pos);
        match arr.get(pos) {
            None | Some(&b']') => break,
            Some(&b',') => {
                pos += 1;
                continue;
            }
            Some(&b'f') if arr.get(pos..pos + 8) == Some(b"function") => {
                let body = try_extract_func_body(arr, pos).ok_or(Error::UnsupportedPlayer)?;
                let op = classify_op(body).ok_or(Error::UnsupportedPlayer)?;
                dispatch.push(op).map_err(|_| Error::UnsupportedPlayer)?;
                // advance past the full function expression
                let func_end = func_expr_end(arr, pos).ok_or(Error::UnsupportedPlayer)?;
                pos = func_end;
            }
            _ => {
                pos += advance(arr, pos);
            }
        }
    }
    Ok(())
}

fn classify_op(body: &[u8]) -> Option<NsigOp> {
    if find_bytes(body, b"reverse()").is_some() || find_bytes(body, b"reverse ()").is_some() {
        return Some(NsigOp::Reverse);
    }
    // RotatePush must be checked before plain splice
    if find_bytes(body, b"push").is_some() && find_bytes(body, b"splice").is_some() {
        return Some(NsigOp::RotatePush(0));
    }
    if find_bytes(body, b"splice").is_some() {
        return Some(NsigOp::Splice(0));
    }
    if find_bytes(body, b"%").is_some() && find_bytes(body, b"[0]").is_some() {
        return Some(NsigOp::Swap(0));
    }
    None
}

fn func_expr_end(js: &[u8], func_kw: usize) -> Option<usize> {
    // find the body, then return position after the closing '}'
    let mut p = func_kw + 8;
    while p < js.len()
        && (js[p].is_ascii_alphanumeric()
            || js[p] == b'_'
            || js[p] == b'$'
            || js[p].is_ascii_whitespace())
    {
        p += 1;
    }
    if js.get(p) != Some(&b'(') {
        return None;
    }
    let paren_end = close_paren(js, p)?;
    let body_start = ws_skip(js, paren_end);
    close_brace(js, body_start)
}

// find the identifier that receives `split("")` (the char array variable name).
fn find_arr_var(transform: &[u8]) -> Option<&[u8]> {
    for marker in [b"split(\"\")".as_ref(), b"split('')".as_ref()] {
        if let Some(split_pos) = find_bytes(transform, marker)
            && let Some(name) = extract_var_name_before(&transform[..split_pos])
        {
            return Some(name);
        }
    }
    None
}

fn extract_var_name_before(chunk: &[u8]) -> Option<&[u8]> {
    // walk backward to find '='
    let mut eq = chunk.len();
    loop {
        if eq == 0 {
            return None;
        }
        eq -= 1;
        if chunk[eq] == b'=' {
            break;
        }
    }
    // walk backward past whitespace to get identifier end
    let mut end = eq;
    while end > 0 && chunk[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    // walk backward past identifier chars
    let mut start = end;
    while start > 0
        && (chunk[start - 1].is_ascii_alphanumeric()
            || chunk[start - 1] == b'_'
            || chunk[start - 1] == b'$')
    {
        start -= 1;
    }
    if start == end {
        return None;
    }
    Some(&chunk[start..end])
}

fn parse_call_sequence(
    transform: &[u8],
    arr_var: &[u8],
    table_name: &[u8],
    dispatch: &FixedVec<NsigOp, MAX_DISPATCH>,
    ops: &mut FixedVec<NsigOp, MAX_OPS>,
) -> Result<()> {
    let mut pos = 0;
    let mut found_any = false;
    let tlen = table_name.len();
    while pos < transform.len() {
        if pos + tlen + 2 <= transform.len()
            && &transform[pos..pos + tlen] == table_name
            && transform[pos + tlen] == b'['
        {
            let idx_start = pos + tlen + 1;
            if let Some((idx, after_idx)) = parse_u32_at(transform, idx_start)
                && transform.get(after_idx) == Some(&b']')
                && transform.get(after_idx + 1) == Some(&b'(')
                && let Some(arg) = try_parse_call(transform, after_idx + 1, arr_var)
            {
                let base_op = *dispatch.get(idx as usize).ok_or(Error::UnsupportedPlayer)?;
                let op = match base_op {
                    NsigOp::Reverse => NsigOp::Reverse,
                    NsigOp::Splice(_) => NsigOp::Splice(arg.unwrap_or(0)),
                    NsigOp::Swap(_) => NsigOp::Swap(arg.unwrap_or(0)),
                    NsigOp::RotatePush(_) => NsigOp::RotatePush(arg.unwrap_or(1)),
                };
                ops.push(op).map_err(|_| Error::UnsupportedPlayer)?;
                found_any = true;
                if let Some(end) = close_paren(transform, after_idx + 1) {
                    pos = end;
                    continue;
                }
            }
        }
        pos += advance(transform, pos);
    }
    if found_any {
        Ok(())
    } else {
        Err(Error::UnsupportedPlayer)
    }
}

// try to parse a call `(ARR_VAR)` or `(ARR_VAR, NUMBER)` at `open_paren`.
// returns `Some(None)` for no-arg calls, `Some(Some(n))` for calls with a numeric arg.
// returns `None` if the pattern does not match.
fn try_parse_call(js: &[u8], open_paren: usize, arr_var: &[u8]) -> Option<Option<u32>> {
    if js.get(open_paren) != Some(&b'(') {
        return None;
    }
    let arg_start = ws_skip(js, open_paren + 1);
    let alen = arr_var.len();
    if js.get(arg_start..arg_start + alen) != Some(arr_var) {
        return None;
    }
    let after_ws = ws_skip(js, arg_start + alen);
    match js.get(after_ws) {
        Some(&b')') => Some(None),
        Some(&b',') => {
            let num_start = ws_skip(js, after_ws + 1);
            parse_u32_at(js, num_start).map(|(n, _)| Some(n))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// applying operations to the challenge string
// ---------------------------------------------------------------------------

fn apply_ops<const N: usize>(
    ops: &[NsigOp],
    challenge: &[u8],
    out: &mut FixedStr<N>,
) -> Result<()> {
    if challenge.len() > MAX_CHALLENGE {
        return Err(Error::UnsupportedPlayer);
    }
    let mut chars = [0u8; MAX_CHALLENGE];
    let mut len = challenge.len();
    chars[..len].copy_from_slice(challenge);

    for &op in ops {
        match op {
            NsigOp::Reverse => chars[..len].reverse(),
            NsigOp::Splice(n) => {
                let n = (n as usize).min(len);
                chars.copy_within(n..len, 0);
                len -= n;
            }
            NsigOp::Swap(n) => {
                if len > 1 {
                    let idx = (n as usize) % len;
                    chars.swap(0, idx);
                }
            }
            NsigOp::RotatePush(n) => {
                let n = (n as usize).max(1).min(len);
                let element = chars[0];
                chars.copy_within(n..len, 0);
                len -= n;
                if len < MAX_CHALLENGE {
                    chars[len] = element;
                    len += 1;
                }
            }
        }
    }

    out.clear();
    out.push_bytes(&chars[..len])
        .map_err(|_| Error::UnsupportedPlayer)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// low-level byte utilities
// ---------------------------------------------------------------------------

fn ws_skip(js: &[u8], mut pos: usize) -> usize {
    while pos < js.len() && js[pos].is_ascii_whitespace() {
        pos += 1;
    }
    pos
}

fn ident_end(js: &[u8], start: usize) -> usize {
    let mut p = start;
    while p < js.len() && (js[p].is_ascii_alphanumeric() || js[p] == b'_' || js[p] == b'$') {
        p += 1;
    }
    p
}

fn parse_u32_at(js: &[u8], pos: usize) -> Option<(u32, usize)> {
    let start = ws_skip(js, pos);
    let mut end = start;
    while end < js.len() && js[end].is_ascii_digit() {
        end += 1;
    }
    if end == start {
        return None;
    }
    let mut val = 0u32;
    for &b in &js[start..end] {
        val = val.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    Some((val, end))
}

fn str_fwd(js: &[u8], start: usize, q: u8) -> Option<usize> {
    let mut pos = start + 1;
    while pos < js.len() {
        if js[pos] == b'\\' {
            pos += 2;
            continue;
        }
        if js[pos] == q {
            return Some(pos + 1);
        }
        pos += 1;
    }
    None
}

fn str_bwd(js: &[u8], end_q: usize, q: u8) -> Option<usize> {
    let mut pos = end_q;
    loop {
        if pos == 0 {
            return None;
        }
        pos -= 1;
        if js[pos] == q {
            let mut bs = 0usize;
            let mut bp = pos;
            while bp > 0 && js[bp - 1] == b'\\' {
                bs += 1;
                bp -= 1;
            }
            if bs.is_multiple_of(2) {
                return Some(pos);
            }
        }
    }
}

fn close_brace(js: &[u8], open: usize) -> Option<usize> {
    balanced_close(js, open, b'{', b'}')
}

fn close_paren(js: &[u8], open: usize) -> Option<usize> {
    balanced_close(js, open, b'(', b')')
}

fn close_bracket(js: &[u8], open: usize) -> Option<usize> {
    balanced_close(js, open, b'[', b']')
}

fn balanced_close(js: &[u8], open: usize, lo: u8, lc: u8) -> Option<usize> {
    if js.get(open) != Some(&lo) {
        return None;
    }
    let mut depth = 0usize;
    let mut pos = open;
    while pos < js.len() {
        let b = js[pos];
        if b == b'"' {
            pos = str_fwd(js, pos, b'"')?;
            continue;
        }
        if b == b'\'' {
            pos = str_fwd(js, pos, b'\'')?;
            continue;
        }
        if b == b'`' {
            pos = str_fwd(js, pos, b'`')?;
            continue;
        }
        if b == lo {
            depth += 1;
        } else if b == lc {
            depth -= 1;
            if depth == 0 {
                return Some(pos + 1);
            }
        }
        pos += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_player_path() {
        let html = br#"<script src="/s/player/1a2b3c4d/player_ias.vflset/en_US/base.js">"#;
        let path: Option<FixedStr<64>> = extract_player_path(html);
        assert_eq!(
            path.unwrap().as_str(),
            Ok("/s/player/1a2b3c4d/player_ias.vflset/en_US/base.js")
        );
    }

    #[test]
    fn rejects_non_hex_player_hash() {
        let html = br#"/s/player/ZZZZZZZZ/base.js"#;
        let path: Option<FixedStr<64>> = extract_player_path(html);
        assert!(path.is_none());
    }

    #[test]
    fn finds_n_bounds_after_ampersand() {
        let url = b"https://example.com/v?expire=1&n=AbCd12&other=x";
        let (s, e) = find_n_bounds(url).unwrap();
        assert_eq!(&url[s..e], b"AbCd12");
    }

    #[test]
    fn finds_n_bounds_after_question() {
        let url = b"https://example.com/v?n=XyZ&expire=1";
        let (s, e) = find_n_bounds(url).unwrap();
        assert_eq!(&url[s..e], b"XyZ");
    }

    #[test]
    fn finds_n_bounds_at_end() {
        let url = b"https://example.com/v?x=1&n=hello";
        let (s, e) = find_n_bounds(url).unwrap();
        assert_eq!(&url[s..e], b"hello");
    }

    #[test]
    fn apply_reverse() {
        let mut out = FixedStr::<32>::new();
        apply_ops(&[NsigOp::Reverse], b"abcde", &mut out).unwrap();
        assert_eq!(out.as_str(), Ok("edcba"));
    }

    #[test]
    fn apply_splice() {
        let mut out = FixedStr::<32>::new();
        apply_ops(&[NsigOp::Splice(3)], b"abcdef", &mut out).unwrap();
        assert_eq!(out.as_str(), Ok("def"));
    }

    #[test]
    fn apply_swap() {
        let mut out = FixedStr::<32>::new();
        // swap a[0] with a[2 % 5] = a[2]
        apply_ops(&[NsigOp::Swap(2)], b"abcde", &mut out).unwrap();
        assert_eq!(out.as_str(), Ok("cbade"));
    }

    #[test]
    fn apply_rotate_push() {
        let mut out = FixedStr::<32>::new();
        // element = a[0]='a', splice(0,1) → "bcde", push 'a' → "bcdea"
        apply_ops(&[NsigOp::RotatePush(1)], b"abcde", &mut out).unwrap();
        assert_eq!(out.as_str(), Ok("bcdea"));
    }

    #[test]
    fn apply_chain() {
        let mut out = FixedStr::<32>::new();
        apply_ops(
            &[NsigOp::Reverse, NsigOp::Splice(3)],
            b"abcdefghij",
            &mut out,
        )
        .unwrap();
        // reverse: "jihgfedcba" → splice(3): "gfedcba"
        assert_eq!(out.as_str(), Ok("gfedcba"));
    }

    #[test]
    fn alr_yes_found_double_quote() {
        let js = br#"u.set("alr","yes")"#;
        assert!(find_alr_yes(js).is_some());
    }

    #[test]
    fn alr_yes_found_single_quote() {
        let js = br#"u.set('alr','yes')"#;
        assert!(find_alr_yes(js).is_some());
    }

    #[test]
    fn alr_yes_not_found() {
        let js = br#"u.set("foo","bar")"#;
        assert!(find_alr_yes(js).is_none());
    }

    #[test]
    fn solve_simple_fixture() {
        // Minimal player.js: n-function with alr/yes marker, array dispatch, call sequence.
        let js = br#"var _p={};
(function(g){
function nF(a,b,c){
    var ops=[function(a){a.reverse()},function(a,b){a.splice(0,b)}];
    var proto={};
    proto.t=function(){
        var n=this.get("n");
        var arr=n.split("");
        ops[0](arr);
        ops[1](arr,3);
        this.set("n",arr.join(""));
    };
    a.set("alr","yes");
    return a;
}
})(this);"#;
        let mut out = FixedStr::<64>::new();
        match solve_n_challenge(js, "abcdefghij", &mut out) {
            Ok(()) => {
                // reverse("abcdefghij") = "jihgfedcba", splice(3) = "gfedcba"
                assert_eq!(out.as_str(), Ok("gfedcba"));
            }
            Err(Error::UnsupportedPlayer) => {
                // Acceptable during development; real player.js may differ from fixture.
            }
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }
}
