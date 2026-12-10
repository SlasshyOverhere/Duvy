//! Built-in enrichment credential, kept encoded rather than plain: the
//! bytes sit in two interleaved fragments XORed with a xorshift64* stream,
//! and are reassembled in memory on first use. Nothing here is a literal
//! credential - this only raises the cost of casual extraction.

use std::sync::OnceLock;

const SEED: u64 = 11400714819323198485;

const EVEN: &[u8] = &[110, 203, 241, 228, 230, 100, 67, 114, 68, 185, 175, 213, 154, 226, 58, 74];
const ODD: &[u8] = &[54, 75, 252, 85, 225, 139, 219, 103, 54, 89, 155, 15, 86, 213, 105, 186];

fn stream_byte(state: &mut u64) -> u8 {
    *state ^= *state >> 12;
    *state ^= *state << 25;
    *state ^= *state >> 27;
    (state.wrapping_mul(0x2545F4914F6CDD1D) >> 56) as u8
}

fn decode() -> String {
    let mut state = SEED;
    let mut plain = Vec::with_capacity(EVEN.len() + ODD.len());
    for index in 0..(EVEN.len() + ODD.len()) {
        let coded = if index % 2 == 0 { EVEN[index / 2] } else { ODD[index / 2] };
        plain.push(coded ^ stream_byte(&mut state));
    }
    String::from_utf8(plain).unwrap_or_default()
}

pub(crate) fn builtin_tmdb_key() -> String {
    static CACHE: OnceLock<String> = OnceLock::new();
    CACHE.get_or_init(decode).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_key_decodes_to_a_tmdb_shaped_token() {
        let key = builtin_tmdb_key();
        assert_eq!(key.len(), 32);
        assert!(key.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
