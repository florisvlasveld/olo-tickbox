//! Order keys. Todoist gives each task, project, section and label a
//! string that sorts where the thing stands ("a0", "a0V", "a1"), so that
//! putting one between two others changes that one alone. The scheme is
//! the widely used "fractional indexing": a first letter says how many
//! digits the whole part has, then come the digits after the point, in
//! base 62.

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn digit(c: u8) -> Option<usize> {
    DIGITS.iter().position(|d| *d == c)
}

/// How long a key's whole part is, its first letter included: "a" has one
/// digit after it, "b" two; "Z" one, "Y" two, for the keys before "a0".
fn whole_len(first: u8) -> Option<usize> {
    match first {
        b'a'..=b'z' => Some((first - b'a') as usize + 2),
        b'A'..=b'Z' => Some((b'Z' - first) as usize + 2),
        _ => None,
    }
}

fn split(key: &str) -> Option<(&str, &str)> {
    let n = whole_len(*key.as_bytes().first()?)?;
    (key.len() >= n && key.bytes().all(|c| digit(c).is_some())).then(|| key.split_at(n))
}

/// The whole part after this one. None when there is none ("zzz…").
fn next_whole(whole: &str) -> Option<String> {
    let mut b = whole.as_bytes().to_vec();
    for i in (1..b.len()).rev() {
        let d = digit(b[i])? + 1;
        if d < 62 {
            b[i] = DIGITS[d];
            return String::from_utf8(b).ok();
        }
        b[i] = b'0';
    }
    match b[0] {
        b'Z' => Some("a0".into()),
        b'z' => None,
        first => {
            b[0] = first + 1;
            // (A longer whole part above "a", a shorter one below it.)
            if b[0] > b'a' {
                b.push(b'0')
            } else {
                b.pop().map(|_| ())?
            }
            String::from_utf8(b).ok()
        }
    }
}

fn previous_whole(whole: &str) -> Option<String> {
    let mut b = whole.as_bytes().to_vec();
    for i in (1..b.len()).rev() {
        let d = digit(b[i])?;
        if d > 0 {
            b[i] = DIGITS[d - 1];
            return String::from_utf8(b).ok();
        }
        b[i] = b'z';
    }
    match b[0] {
        b'a' => Some("Zz".into()),
        b'A' => None,
        first => {
            b[0] = first - 1;
            if b[0] < b'Z' {
                b.push(b'z')
            } else {
                b.pop().map(|_| ())?
            }
            String::from_utf8(b).ok()
        }
    }
}

/// Digits after the point that stand between `a` and `b` (no `b`: the
/// end). `a` sorts before `b`, and neither ends in a zero.
fn middle(a: &str, b: Option<&str>) -> String {
    if let Some(b) = b {
        let same = b.bytes().enumerate().take_while(|(i, c)| a.as_bytes().get(*i).copied().unwrap_or(b'0') == *c).count();
        if same > 0 {
            return format!("{}{}", &b[..same], middle(a.get(same..).unwrap_or(""), Some(&b[same..])));
        }
    }
    let low = a.bytes().next().and_then(digit).unwrap_or(0);
    let high = b.and_then(|b| b.bytes().next()).and_then(digit).unwrap_or(62);
    if high - low > 1 {
        return (DIGITS[(low + high) / 2] as char).to_string();
    }
    match b {
        Some(b) if b.len() > 1 => b[..1].to_owned(),
        _ => format!("{}{}", DIGITS[low] as char, middle(a.get(1..).unwrap_or(""), None)),
    }
}

/// A key that sorts after `before` and before `after`. None when the two
/// aren't in order, or aren't keys: the caller then writes every place
/// anew ([`spread`]).
pub fn between(before: Option<&str>, after: Option<&str>) -> Option<String> {
    if let (Some(a), Some(b)) = (before, after)
        && a >= b
    {
        return None;
    }
    match (before, after) {
        (None, None) => Some("a0".into()),
        (None, Some(b)) => {
            let (whole, rest) = split(b)?;
            if !rest.is_empty() { Some(whole.into()) } else { previous_whole(whole) }
        }
        (Some(a), None) => {
            let (whole, rest) = split(a)?;
            Some(next_whole(whole).unwrap_or_else(|| format!("{whole}{}", middle(rest, None))))
        }
        (Some(a), Some(b)) => {
            let ((wa, ra), (wb, rb)) = (split(a)?, split(b)?);
            if wa == wb {
                return Some(format!("{wa}{}", middle(ra, Some(rb))));
            }
            let next = next_whole(wa)?;
            Some(if next.as_str() < b { next } else { format!("{wa}{}", middle(ra, None)) })
        }
    }
}

/// `n` keys in order, for a list whose own can't be used.
pub fn spread(n: usize) -> Vec<String> {
    let mut keys: Vec<String> = Vec::with_capacity(n);
    for _ in 0..n {
        let next = between(keys.last().map(String::as_str), None).unwrap_or_else(|| "a0".into());
        keys.push(next);
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thing dropped between any two others lands between them, however
    /// often it is done at one place, before the first and after the last.
    #[test]
    fn a_key_lands_where_it_is_dropped() {
        let mut keys = spread(80);
        assert!(keys.is_sorted() && keys[0] == "a0" && keys[62] == "b00", "{keys:?}");
        for at in [0usize, 1, 40, 41, 80, 7, 7, 7, 7, 7, 7, 7, 7, 0, 0, 0] {
            let key = between(at.checked_sub(1).map(|i| keys[i].as_str()), keys.get(at).map(String::as_str)).unwrap();
            keys.insert(at, key);
            assert!(keys.windows(2).all(|w| w[0] < w[1]), "at {at}: {keys:?}");
        }
        // Todoist's own look: "a1V" is half way between "a1" and "a2".
        assert_eq!(between(Some("a1"), Some("a2")).unwrap(), "a1V");
        for _ in 0..300 {
            let key = between(Some(&keys[3]), Some(&keys[4])).unwrap();
            assert!(!key.ends_with('0') || key.len() == 2, "{key}");
            keys.insert(4, key);
            assert!(keys[3] < keys[4] && keys[4] < keys[5]);
        }
        // Two that are out of order, or no keys at all: the caller is told.
        assert_eq!(between(Some("a2"), Some("a1")), None);
        assert_eq!(between(Some("a1"), Some("a1")), None);
        assert_eq!(between(Some("?"), None), None);
    }
}
