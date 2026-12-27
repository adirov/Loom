use crate::binary::Constants;
use crate::environment::Query;
use crate::model::Value;
use crate::session::Input;
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, STATE_BYTES, STRING_BYTES};

use super::{batch::Reply, format_host};

enum Field {
    Scalar(Value),
    Text { start: u32, end: u32 },
    Emoji { start: u32, end: u32 },
}

#[derive(Default)]
pub struct FormatBatch {
    ends: Vec<u32>,
    fields: Vec<Field>,
    text: String,
}

impl FormatBatch {
    pub fn push(&mut self, row: &[Input<'_>]) -> Result<()> {
        if row.is_empty() || row.len() > 9 || self.ends.len() == COLLECTION_LIMIT {
            return Err(Error::Limit("formatter rows"));
        }
        let mut size = self.bytes() + size_of::<u32>() + row.len() * size_of::<Field>();
        for field in row {
            match field {
                Input::Text(text) if text.len() <= STRING_BYTES => size += text.len(),
                Input::Text(_) => return Err(Error::Limit("formatter text")),
                Input::Null | Input::Bool(_) | Input::Int(_) | Input::Double(_) => {}
                _ => return Err(Error::InvalidReference),
            }
        }
        if size > STATE_BYTES {
            return Err(Error::Limit("formatter bytes"));
        }
        for &field in row {
            let field = match field {
                Input::Text(text) => {
                    let start = self.text.len() as u32;
                    self.text.push_str(text);
                    Field::Text {
                        start,
                        end: self.text.len() as u32,
                    }
                }
                Input::Null => Field::Scalar(Value::Null),
                Input::Bool(b) => Field::Scalar(Value::Bool(b)),
                Input::Int(i) => Field::Scalar(Value::Int(i)),
                Input::Double(d) => Field::Scalar(Value::Double(d)),
                _ => unreachable!(),
            };
            self.fields.push(field);
        }
        self.ends.push(self.fields.len() as u32);
        Ok(())
    }

    pub fn push_emoji(&mut self, properties: &[u8]) -> Result<()> {
        if properties.len() > STRING_BYTES
            || self.ends.len() == COLLECTION_LIMIT
            || self.bytes() + size_of::<u32>() + size_of::<Field>() + properties.len() > STATE_BYTES
        {
            return Err(Error::Limit("emoji reply"));
        }
        if properties.iter().any(|&p| p > 7) {
            return Err(Error::InvalidReference);
        }
        let start = self.text.len() as u32;
        self.text
            .push_str(std::str::from_utf8(properties).map_err(|_| Error::InvalidReference)?);
        self.fields.push(Field::Emoji {
            start,
            end: self.text.len() as u32,
        });
        self.ends.push(self.fields.len() as u32);
        Ok(())
    }

    fn bytes(&self) -> usize {
        self.text.len()
            + self.ends.len() * size_of::<u32>()
            + self.fields.len() * size_of::<Field>()
    }

    pub(crate) fn import(
        &self,
        constants: &Constants<'_>,
        arena: &mut Arena,
        requests: &[Query<'_>],
        positions: &[usize],
        output: &mut [Reply],
        remaining: usize,
    ) -> Result<()> {
        if self.ends.len() != requests.len() || positions.len() != requests.len() {
            return Err(Error::InvalidReference);
        }
        if self.bytes() > remaining {
            return Err(Error::Limit("environment answer bytes"));
        }
        let mut start = 0;
        let mut values = [Value::Null; 9];
        for ((req, &at), &end) in requests.iter().zip(positions).zip(&self.ends) {
            let row = &self.fields[start..end as usize];
            start = end as usize;
            let output = output.get_mut(at).ok_or(Error::InvalidReference)?;
            if req.opcode == 101 {
                let [Field::Emoji { start, end }] = row else {
                    return Err(Error::InvalidReference);
                };
                let flags = &self.text.as_bytes()[*start as usize..*end as usize];
                let source = req.arguments.first().copied().unwrap_or(Value::Null);
                *output = Reply::Value(super::emoji::normalize(
                    constants,
                    arena,
                    source,
                    Some(flags),
                )?);
                continue;
            }
            if !matches!(req.opcode, 55..=60 | 65..=67 | 75 | 81..=87 | 102 | 103 | 106 | 107) {
                return Err(Error::InvalidReference);
            }
            for (value, field) in values.iter_mut().zip(row) {
                *value = match *field {
                    Field::Scalar(v) => v,
                    Field::Emoji { .. } => return Err(Error::InvalidReference),
                    Field::Text { start, end } => {
                        arena.push_text(&self.text[start as usize..end as usize])?
                    }
                };
            }
            let result = format_host::finish(
                constants,
                arena,
                req.opcode,
                req.arguments,
                &values[..row.len()],
            )?;
            *output = Reply::Value(result);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Values;

    #[test]
    fn emoji_flags_share_the_batch_and_do_not_enter_the_value_arena() {
        let c = Constants::default();
        let mut arena = Arena::default();
        let text = arena.push_text("✈️").unwrap();
        let mut batch = FormatBatch::default();
        assert_eq!(batch.push_emoji(&[8]), Err(Error::InvalidReference));
        batch.push_emoji(&[1, 4]).unwrap();
        let before = arena.used_bytes();
        let mut result = [Reply::Value(Value::Null)];
        batch
            .import(
                &c,
                &mut arena,
                &[Query {
                    opcode: 101,
                    arguments: &[text],
                }],
                &[0],
                &mut result,
                STATE_BYTES,
            )
            .unwrap();
        assert!(matches!(result[0], Reply::Value(value) if value == text));
        assert_eq!(arena.used_bytes(), before);
    }

    #[test]
    fn temporary_native_buffers_are_copied_and_failed_rows_are_atomic() {
        let c = Constants::default();
        let mut a = Arena::default();
        let mut batch = FormatBatch::default();
        let mut native = String::from("1 234");
        batch.push(&[Input::Text(&native)]).unwrap();
        native.clear();
        assert_eq!(
            batch.push(&[Input::Text("x"), Input::List(&[])]),
            Err(Error::InvalidReference)
        );
        assert_eq!(
            batch.push(&[Input::Text(&"a".repeat(STRING_BYTES + 1))]),
            Err(Error::Limit("formatter text"))
        );
        batch.push(&[Input::Int(60), Input::Text("1 min")]).unwrap();
        let requests = [
            Query {
                opcode: 55,
                arguments: &[Value::Int(1234)],
            },
            Query {
                opcode: 60,
                arguments: &[Value::Int(60)],
            },
        ];
        let mut output = [Reply::Value(Value::Null), Reply::Value(Value::Null)];
        assert!(
            batch
                .import(&c, &mut a, &requests[..1], &[0], &mut output, STATE_BYTES)
                .is_err()
        );
        assert!(
            batch
                .import(&c, &mut a, &requests, &[1, 0], &mut output, 1)
                .is_err()
        );
        batch
            .import(&c, &mut a, &requests, &[1, 0], &mut output, STATE_BYTES)
            .unwrap();
        let v = Values {
            constants: &c,
            arena: &a,
        };
        for (slot, expected) in output.iter().zip(["1 min", "1 234"]) {
            let Reply::Value(Value::String(id)) = slot else {
                panic!()
            };
            assert_eq!(v.string(*id).unwrap(), expected);
        }
    }
}
