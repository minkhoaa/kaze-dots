#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Availability {
    #[default]
    Unknown,
    No,
    Yes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Input,
    Output,
    Other(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub index: i32,
    pub device: i32,
    pub direction: Direction,
    pub availability: Availability,
    pub priority: i32,
    pub muted: bool,
}

pub fn active_audio_device_route(
    routes: &[Route],
    direction: Direction,
    device: Option<i32>,
) -> Option<&Route> {
    let mut best: Option<&Route> = None;
    for route in routes {
        if route.index < 0
            || route.direction != direction
            || route.availability == Availability::No
            || device.is_some_and(|d| d != route.device)
        {
            continue;
        }
        let rank = |r: &Route| (r.availability == Availability::Yes, r.priority);
        if best.is_none_or(|current| rank(route) > rank(current)) {
            best = Some(route);
        }
    }
    best
}

pub fn audio_node_route_available(
    node: &[Route],
    device: &[Route],
    direction: Direction,
    profile: Option<i32>,
) -> bool {
    active_audio_device_route(node, direction, None).is_some()
        || active_audio_device_route(device, direction, profile).is_some()
        || (!node.iter().any(|r| r.direction == direction)
            && !device
                .iter()
                .any(|r| r.direction == direction && profile.is_none_or(|d| r.device == d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_availability_wins_and_input_profiles_stay_separate() {
        let route = Route {
            index: 0,
            device: 1,
            direction: Direction::Input,
            availability: Availability::Unknown,
            priority: 50,
            muted: false,
        };
        let routes = [
            route,
            Route {
                index: 1,
                priority: 0,
                availability: Availability::Yes,
                ..route
            },
        ];
        assert_eq!(
            active_audio_device_route(&routes, Direction::Input, Some(1)),
            Some(&routes[1])
        );
        let absent = [Route {
            availability: Availability::No,
            ..route
        }];
        assert!(!audio_node_route_available(
            &[],
            &absent,
            Direction::Input,
            Some(1)
        ));
        assert!(audio_node_route_available(
            &[],
            &absent,
            Direction::Input,
            Some(2)
        ));
    }
}
