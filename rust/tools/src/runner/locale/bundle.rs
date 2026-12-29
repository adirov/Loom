use super::zones::{Day, Rules, Switch, Yearly};

struct Bundle<'a> {
    root: &'a [u8],
    wide: usize,
}

fn wide(bytes: &[u8], at: usize) -> Option<usize> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_le_bytes(pair.try_into().ok()?)))
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(four.try_into().ok()?))
}

fn place(resource: u32) -> (u32, usize) {
    (resource >> 28, (resource & 0x0fff_ffff) as usize)
}

impl<'a> Bundle<'a> {
    fn new(file: &'a [u8]) -> Option<Self> {
        let little = file.get(2..4)? == [0xda, 0x27] && *file.get(8)? == 0;
        if !little || file.get(12..16)? != b"ResB" {
            return None;
        }
        let root = file.get(wide(file, 0)?..)?;
        Some(Self {
            root,
            wide: word(root, 8)? as usize * 4,
        })
    }

    fn items(&self, resource: u32) -> Option<Vec<u32>> {
        let (kind, at) = place(resource);
        let string = |unit: usize| 6 << 28 | unit as u32;
        let units = self.wide + at * 2;
        let words = at * 4;
        let (count, first) = match kind {
            2 => {
                let count = wide(self.root, words)?;
                (count, words + 2 + count * 2 + (count + 1) % 2 * 2)
            }
            5 => {
                let count = wide(self.root, units)?;
                return (0..count)
                    .map(|i| wide(self.root, units + 2 + (count + i) * 2).map(string))
                    .collect();
            }
            8 => (word(self.root, words)? as usize, words + 4),
            9 => {
                return (0..wide(self.root, units)?)
                    .map(|i| wide(self.root, units + 2 + i * 2).map(string))
                    .collect();
            }
            _ => return None,
        };
        (0..count).map(|i| word(self.root, first + i * 4)).collect()
    }

    fn named(&self, table: u32, name: &str) -> Option<u32> {
        let (kind, at) = place(table);
        let start = match kind {
            2 => at * 4,
            5 => self.wide + at * 2,
            _ => return None,
        };
        let index = (0..wide(self.root, start)?).find(|i| {
            wide(self.root, start + 2 + i * 2)
                .and_then(|key| self.root.get(key..))
                .is_some_and(|key| {
                    key.strip_prefix(name.as_bytes())
                        .is_some_and(|rest| rest.first() == Some(&0))
                })
        })?;
        self.items(table)?.get(index).copied()
    }

    fn text(&self, resource: u32) -> Option<String> {
        let (kind, at) = place(resource);
        let (start, length) = match kind {
            0 if at == 0 => return Some(String::new()),
            0 => (at * 4 + 4, word(self.root, at * 4)? as usize),
            6 => {
                let start = self.wide + at * 2;
                match wide(self.root, start)? {
                    first @ 0xdc00..0xdfef => (start + 2, first & 0x3ff),
                    0xdfef..=0xdfff => return None,
                    _ => {
                        let length = (0..64).find(|i| wide(self.root, start + i * 2) == Some(0))?;
                        (start, length)
                    }
                }
            }
            _ => return None,
        };
        let units = self
            .root
            .get(start..start.checked_add(length.checked_mul(2)?)?)?;
        let units = units
            .chunks_exact(2)
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]));
        char::decode_utf16(units).collect::<Result<_, _>>().ok()
    }

    fn numbers(&self, resource: u32) -> Option<Vec<i64>> {
        let (kind, at) = place(resource);
        if kind != 14 {
            return None;
        }
        let count = word(self.root, at * 4)? as usize;
        let bytes = self.root.get(at * 4 + 4..)?.get(..count.checked_mul(4)?)?;
        let numbers = bytes.chunks_exact(4);
        Some(
            numbers
                .map(|n| i64::from(i32::from_le_bytes([n[0], n[1], n[2], n[3]])))
                .collect(),
        )
    }

    fn integer(&self, resource: u32) -> Option<i64> {
        let (kind, _) = place(resource);
        (kind == 7).then_some(i64::from((resource << 4) as i32 >> 4))
    }

    fn bytes(&self, resource: u32) -> Option<&'a [u8]> {
        let (kind, at) = place(resource);
        if kind != 1 {
            return None;
        }
        let count = word(self.root, at * 4)? as usize;
        self.root.get(at * 4 + 4..)?.get(..count)
    }

    fn rules(&self, root: u32, zone: u32) -> Option<Rules> {
        let list = |name: &str| match self.named(zone, name) {
            Some(resource) => self.numbers(resource),
            None => Some(Vec::new()),
        };
        let pairs = |name: &str| -> Option<Vec<i64>> {
            let halves = list(name)?;
            Some(
                halves
                    .chunks_exact(2)
                    .map(|pair| pair[0] << 32 | pair[1] & 0xffff_ffff)
                    .collect(),
            )
        };
        let offsets = list("typeOffsets")?;
        let offset = |kind: usize| Some(offsets.get(kind * 2)? + offsets.get(kind * 2 + 1)?);
        let mut times = pairs("transPre32")?;
        times.extend(list("trans")?);
        times.extend(pairs("transPost32")?);
        let kinds = match self.named(zone, "typeMap") {
            Some(resource) => self.bytes(resource)?,
            None => &[],
        };
        if kinds.len() != times.len() {
            return None;
        }
        let changes = times
            .into_iter()
            .zip(kinds)
            .map(|(time, &kind)| Some((time, offset(usize::from(kind))?)))
            .collect::<Option<Vec<_>>>()?;
        let last = match self.named(zone, "finalRule") {
            Some(rule) => {
                let rule = self.named(self.named(root, "Rules")?, &self.text(rule)?)?;
                let standard = self.integer(self.named(zone, "finalRaw")?)?;
                let year = self.integer(self.named(zone, "finalYear")?)?;
                Some((year, yearly(standard, &self.numbers(rule)?)?))
            }
            None => None,
        };
        Some(Rules::new(changes, offset(0)?, last))
    }
}

fn yearly(standard: i64, rule: &[i64]) -> Option<Yearly> {
    let &[
        start_month,
        start_day,
        start_weekday,
        start_time,
        start_mode,
        end_month,
        end_day,
        end_weekday,
        end_time,
        end_mode,
        saving,
    ] = rule
    else {
        return None;
    };
    let switch = |month: i64, day: i64, weekday: i64, seconds: i64, mode: i64, before: i64| {
        let month = month + 1;
        let day = match (weekday, day) {
            (0, _) => Day::Date { month, day },
            (1..=7, -1) => Day::Until {
                month,
                day: 31,
                weekday: weekday - 1,
            },
            (1..=7, 1..=4) => Day::From {
                month,
                day: day * 7 - 6,
                weekday: weekday - 1,
            },
            (-7..=-1, 1..) => Day::From {
                month,
                day,
                weekday: -weekday - 1,
            },
            (-7..=-1, ..=-1) => Day::Until {
                month,
                day: -day,
                weekday: -weekday - 1,
            },
            _ => return None,
        };
        let shift = match mode {
            0 => 0,
            1 => before - standard,
            2 => before,
            _ => return None,
        };
        (1..=12).contains(&month).then_some(Switch {
            day,
            seconds: seconds + shift,
        })
    };
    let summer = standard + saving;
    Some(Yearly {
        standard,
        summer: Some((
            summer,
            switch(
                start_month,
                start_day,
                start_weekday,
                start_time,
                start_mode,
                standard,
            )?,
            switch(end_month, end_day, end_weekday, end_time, end_mode, summer)?,
        )),
    })
}

pub(super) fn read(file: &[u8], name: &str) -> Option<Option<Rules>> {
    let bundle = Bundle::new(file)?;
    let root = word(bundle.root, 0)?;
    let names = bundle.items(bundle.named(root, "Names")?)?;
    let zones = bundle.items(bundle.named(root, "Zones")?)?;
    let mut complete = names.len() == zones.len() && !names.is_empty();
    let index = names.iter().position(|&item| match bundle.text(item) {
        Some(text) => text == name,
        None => {
            complete = false;
            false
        }
    });
    let Some(index) = index else {
        return complete.then_some(None);
    };
    let mut zone = *zones.get(index)?;
    if let Some(target) = bundle.integer(zone) {
        zone = *zones.get(usize::try_from(target).ok()?)?;
    }
    bundle.rules(root, zone).map(Some)
}

#[cfg(any(windows, test))]
pub(super) fn usual_name(file: &[u8], windows_name: &str) -> Option<String> {
    let bundle = Bundle::new(file)?;
    let names = bundle.named(word(bundle.root, 0)?, "mapTimezones")?;
    let places = bundle.named(names, windows_name)?;
    bundle.text(bundle.named(places, "001")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Writer(Vec<u8>);

    impl Writer {
        fn put(&mut self, kind: u32, parts: &[&[u8]]) -> u32 {
            let at = self.0.len() / 4;
            self.0.extend(parts.concat());
            self.0.resize(self.0.len().next_multiple_of(4), 0);
            kind << 28 | at as u32
        }

        fn text(&mut self, text: &str) -> u32 {
            let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            self.put(0, &[&(text.len() as u32).to_le_bytes(), &units, &[0, 0]])
        }

        fn numbers(&mut self, numbers: &[i32]) -> u32 {
            let bytes: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
            self.put(14, &[&(numbers.len() as u32).to_le_bytes(), &bytes])
        }

        fn list(&mut self, items: &[u32]) -> u32 {
            let bytes: Vec<u8> = items.iter().flat_map(|n| n.to_le_bytes()).collect();
            self.put(8, &[&(items.len() as u32).to_le_bytes(), &bytes])
        }

        fn table(&mut self, items: &[(&str, u32)]) -> u32 {
            let mut keys = (items.len() as u16).to_le_bytes().to_vec();
            for (name, _) in items {
                keys.extend((self.0.len() as u16).to_le_bytes());
                self.put(0, &[name.as_bytes(), &[0]]);
            }
            keys.resize(keys.len().next_multiple_of(4), 0);
            let bytes: Vec<u8> = items.iter().flat_map(|(_, n)| n.to_le_bytes()).collect();
            self.put(2, &[&keys, &bytes])
        }
    }

    fn file(root: u32, out: &mut Writer) -> Vec<u8> {
        out.0[..4].copy_from_slice(&root.to_le_bytes());
        let mut file = vec![16, 0, 0xda, 0x27, 0, 0, 0, 0, 0, 0, 0, 0];
        file.extend(b"ResB");
        file.extend(&out.0);
        file
    }

    #[test]
    fn a_name_of_windows_leads_to_the_usual_one() {
        let mut out = Writer(vec![0; 12]);
        let names = ["Test/World", "Test/Land Test/Other"].map(|name| out.text(name));
        let places = out.table(&[("001", names[0]), ("LA", names[1])]);
        let elsewhere = out.table(&[("LA", names[1])]);
        let zones = out.table(&[
            ("Elsewhere Standard Time", elsewhere),
            ("Test Standard Time", places),
        ]);
        let root = out.table(&[("mapTimezones", zones)]);
        let file = file(root, &mut out);
        assert_eq!(
            usual_name(&file, "Test Standard Time").as_deref(),
            Some("Test/World")
        );
        for name in [
            "Test Standard",
            "Test Standard Time 2",
            "Elsewhere Standard Time",
            "",
        ] {
            assert_eq!(usual_name(&file, name), None, "{name}");
        }
        assert_eq!(
            usual_name(&file[..file.len() / 2], "Test Standard Time"),
            None
        );
    }

    #[test]
    fn an_unreadable_name_cannot_rule_out_a_zone() {
        let mut out = Writer(vec![0; 12]);
        let names = out.list(&[u32::MAX]);
        let zones = out.list(&[7 << 28]);
        let root = out.table(&[("Names", names), ("Zones", zones)]);
        assert!(read(&file(root, &mut out), "Test/Zone").is_none());
    }

    #[test]
    fn a_bundle_gives_a_zone_and_its_other_name() {
        let mut out = Writer(vec![0; 12]);
        let offsets = out.numbers(&[3_600, 0, 3_600, 3_600]);
        let times = out.numbers(&[100]);
        let kinds = out.put(1, &[&1_u32.to_le_bytes(), &[1]]);
        let rule = out.text("EU");
        let zone = out.table(&[
            ("finalRaw", 7 << 28 | 3_600),
            ("finalRule", rule),
            ("finalYear", 7 << 28 | 2_000),
            ("trans", times),
            ("typeMap", kinds),
            ("typeOffsets", offsets),
        ]);
        let changes = out.numbers(&[2, -31, -1, 3_600, 2, 9, -31, -1, 3_600, 2, 3_600]);
        let rules = out.table(&[("EU", changes)]);
        let names = [out.text("Test/Zone"), out.text("Test/Same")];
        let names = out.list(&names);
        let zones = out.list(&[zone, 7 << 28]);
        let root = out.table(&[("Names", names), ("Rules", rules), ("Zones", zones)]);
        let mut file = file(root, &mut out);
        for name in ["Test/Zone", "Test/Same"] {
            let rules = read(&file, name).unwrap().unwrap();
            for (at, offset) in [
                (99, 3_600),
                (100, 7_200),
                (1_711_846_799, 3_600),
                (1_711_846_800, 7_200),
                (1_729_990_799, 7_200),
                (1_729_990_800, 3_600),
            ] {
                assert_eq!(rules.offset(at), offset, "{name} at {at}");
            }
        }
        assert!(matches!(read(&file, "Test/Other"), Some(None)));
        assert!(read(&file[..file.len() / 2], "Test/Zone").is_none());
        file[12] = 0;
        assert!(read(&file, "Test/Zone").is_none());
    }
}
