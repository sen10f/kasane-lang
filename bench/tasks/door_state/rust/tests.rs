#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(door_state(""), DoorState::Closed);
        assert_eq!(door_state("o"), DoorState::Open);
        assert_eq!(door_state("oc"), DoorState::Closed);
        assert_eq!(door_state("l"), DoorState::Locked);
        assert_eq!(door_state("lu"), DoorState::Closed);
        assert_eq!(door_state("ol"), DoorState::Open);
        assert_eq!(door_state("cl"), DoorState::Locked);
    }

    #[test]
    fn test_edges() {
        assert_eq!(door_state("lo"), DoorState::Locked);
        assert_eq!(door_state("luo"), DoorState::Open);
        assert_eq!(door_state("olc"), DoorState::Closed);
        assert_eq!(door_state("ocl"), DoorState::Locked);
        assert_eq!(door_state("uu"), DoorState::Closed);
        assert_eq!(door_state("lxoo"), DoorState::Locked);
        assert_eq!(door_state("ocolu"), DoorState::Open);
    }
}
