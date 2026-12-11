#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(turnstile("cp"), 1);
        assert_eq!(turnstile("cpcp"), 2);
        assert_eq!(turnstile("ccp"), 1);
        assert_eq!(turnstile("pp"), 0);
        assert_eq!(turnstile("cpp"), 1);
        assert_eq!(turnstile(""), 0);
        assert_eq!(turnstile("c x p"), 1);
    }

    #[test]
    fn test_alarm() {
        assert_eq!(turnstile("pppcp"), 0);
        assert_eq!(turnstile("pppccp"), 1);
        assert_eq!(turnstile("ppcpp"), 1);
        assert_eq!(turnstile("ppcppcp"), 2);
        assert_eq!(turnstile("ppxp"), 0);
        assert_eq!(turnstile("pppppcp"), 0);
        assert_eq!(turnstile("ppppccp"), 1);
    }
}
