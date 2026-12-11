#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(traffic_after(Light::Red, 0), Light::Red);
        assert_eq!(traffic_after(Light::Red, 1), Light::Green);
        assert_eq!(traffic_after(Light::Red, 2), Light::Yellow);
        assert_eq!(traffic_after(Light::Red, 3), Light::Red);
        assert_eq!(traffic_after(Light::Green, 1), Light::Yellow);
    }

    #[test]
    fn test_edges() {
        assert_eq!(traffic_after(Light::Yellow, 1), Light::Red);
        assert_eq!(traffic_after(Light::Yellow, 2), Light::Green);
        assert_eq!(traffic_after(Light::Green, 4000000000), Light::Yellow);
        assert_eq!(traffic_after(Light::Yellow, 4294967295), Light::Yellow);
    }
}
