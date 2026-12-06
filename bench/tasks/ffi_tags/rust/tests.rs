// 依存 cmix の代わり (Kasane 版の fixture/cmix/native/cmix.c と同じ変換)。答案には見せない。
pub mod cmix {
    pub fn tag(mut x: u64) -> u64 {
        x ^= 0x6a09e667f3bcc909;
        x = x.wrapping_mul(0x9e3779b97f4a7c15);
        x ^= x >> 31;
        x = x.wrapping_mul(0xbf58476d1ce4e5b9);
        x ^= x >> 29;
        x ^ 0x510e527fade682d1
    }
}

#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_values() {
        assert_eq!(tags(&[1, 42, 0, u64::MAX]), vec![560654025191203474, 15048142270240439344, 13177096485502257515, 2688286817808038989]);
    }

    #[test]
    fn test_order() {
        assert_eq!(tags(&[2, 1, 2]), vec![11066074913618502855, 560654025191203474, 11066074913618502855]);
    }

    #[test]
    fn test_empty() {
        assert_eq!(tags(&[]), Vec::<u64>::new());
    }
}
