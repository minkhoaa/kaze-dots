pub const NO_MATCH_SCORE: f64 = f64::NEG_INFINITY;
const MAX_LEN: usize = 1024;

pub fn score(pattern: &str, text: &str) -> f64 {
    if pattern.is_empty() {
        return 0.0;
    }
    let pattern = pattern.split('\0').next().unwrap_or_default().as_bytes();
    let text = text.split('\0').next().unwrap_or_default().as_bytes();
    if pattern.is_empty() || pattern.len() > text.len() || text.len() > MAX_LEN {
        return NO_MATCH_SCORE;
    }
    let mut chars = text.iter();
    if !pattern
        .iter()
        .all(|wanted| chars.any(|ch| ch.eq_ignore_ascii_case(wanted)))
    {
        return NO_MATCH_SCORE;
    }
    if pattern.len() == text.len() {
        return 1024.0;
    }
    let mut bonuses = [0.0; MAX_LEN];
    let mut prev = b'/';
    for (bonus, &ch) in bonuses.iter_mut().zip(text) {
        if ch.is_ascii_alphanumeric() {
            *bonus = match prev {
                b'/' => 0.9,
                b'-' | b'_' | b' ' => 0.8,
                b'.' => 0.6,
                _ if ch.is_ascii_uppercase() && prev.is_ascii_lowercase() => 0.7,
                _ => 0.0,
            };
        }
        prev = ch;
    }
    let mut d = [NO_MATCH_SCORE; MAX_LEN];
    let mut m = [NO_MATCH_SCORE; MAX_LEN];
    for (i, wanted) in pattern.iter().enumerate() {
        let mut best = NO_MATCH_SCORE;
        let mut prev_d = NO_MATCH_SCORE;
        let mut prev_m = NO_MATCH_SCORE;
        let gap = if i + 1 == pattern.len() {
            -0.005
        } else {
            -0.01
        };
        for (j, ch) in text.iter().enumerate() {
            let exact = if !ch.eq_ignore_ascii_case(wanted) {
                NO_MATCH_SCORE
            } else if i == 0 {
                j as f64 * -0.005 + bonuses[j]
            } else {
                (prev_m + bonuses[j]).max(prev_d + 1.0)
            };
            (prev_d, prev_m) = (d[j], m[j]);
            best = exact.max(best + gap);
            (d[j], m[j]) = (exact, best);
        }
    }
    m[text.len() - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fzy_scores_and_limits() {
        assert_eq!(score("FIREFOX", "firefox"), 1024.0);
        assert_eq!(score("", ""), 0.0);
        assert_eq!(score("abc", "acb"), NO_MATCH_SCORE);
        assert_eq!(score("a", &"a".repeat(1025)), NO_MATCH_SCORE);
        assert!((score("fb", "fooBar") - 1.57).abs() < 1e-10);
        assert!((score("ab", "abx") - 1.895).abs() < 1e-10);
    }
}
