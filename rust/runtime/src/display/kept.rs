#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptRange {
    pub first: u32,
    pub before: u32,
    pub count: u32,
}

pub struct KeptCommands<'a> {
    ranges: &'a [KeptRange],
}

impl<'a> KeptCommands<'a> {
    pub fn new(ranges: &'a [KeptRange]) -> Self {
        Self { ranges }
    }

    pub fn before(&mut self, command: u32) -> Option<u32> {
        while let [range, rest @ ..] = self.ranges
            && command >= range.first.saturating_add(range.count)
        {
            self.ranges = rest;
        }
        let range = self.ranges.first()?;
        command.checked_sub(range.first).map(|at| range.before + at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_commands_inside_a_range_have_a_place_before() {
        let ranges = [
            KeptRange { first: 2, before: 5, count: 2 },
            KeptRange { first: 4, before: 9, count: 1 },
            KeptRange { first: 7, before: 0, count: 2 },
        ];
        let mut kept = KeptCommands::new(&ranges);
        let found: Vec<_> = (0..10).map(|command| kept.before(command)).collect();
        assert_eq!(found, [None, None, Some(5), Some(6), Some(9), None, None, Some(0), Some(1), None]);
        assert_eq!(KeptCommands::new(&[]).before(0), None);
    }
}
