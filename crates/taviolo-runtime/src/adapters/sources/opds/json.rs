//! The maintained JSON deserializer owns syntax; this visitor bounds retained values.
use super::*;
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
const MAX_FIELDS: usize = 128;
struct Budget {
    limits: OpdsLimits,
    nodes: usize,
    failure: Option<OpdsError>,
}
impl Budget {
    fn fail<E: Error>(&mut self, error: OpdsError) -> E {
        self.failure.get_or_insert(error);
        E::custom("bounded OPDS value refused")
    }
    fn node<E: Error>(&mut self) -> Result<(), E> {
        if self.nodes >= self.limits.nodes {
            return Err(self.fail(OpdsError::LimitExceeded));
        }
        self.nodes += 1;
        Ok(())
    }
    fn string<E: Error>(&mut self, value: &str) -> Result<(), E> {
        if value.len() > self.limits.text {
            return Err(self.fail(OpdsError::LimitExceeded));
        }
        Ok(())
    }
}
struct Seed<'a> {
    budget: &'a mut Budget,
    depth: usize,
}
impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        if self.depth > self.budget.limits.depth {
            return Err(self.budget.fail(OpdsError::LimitExceeded));
        }
        self.budget.node()?;
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Seed<'_> {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a bounded JSON value")
    }
    fn visit_bool<E: Error>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }
    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_i64<E: Error>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Number(Number::from(v)))
    }
    fn visit_u64<E: Error>(self, v: u64) -> Result<Value, E> {
        Ok(Value::Number(Number::from(v)))
    }
    fn visit_f64<E: Error>(self, v: f64) -> Result<Value, E> {
        Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| self.budget.fail(OpdsError::InvalidDocument))
    }
    fn visit_str<E: Error>(self, v: &str) -> Result<Value, E> {
        self.budget.string(v)?;
        Ok(Value::String(v.to_owned()))
    }
    fn visit_string<E: Error>(self, v: String) -> Result<Value, E> {
        self.budget.string(&v)?;
        Ok(Value::String(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = a.next_element_seed(Seed {
            budget: self.budget,
            depth: self.depth + 1,
        })? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = a.next_key::<String>()? {
            self.budget.node()?;
            self.budget.string(&key)?;
            if values.len() >= MAX_FIELDS {
                return Err(self.budget.fail(OpdsError::LimitExceeded));
            }
            if values.contains_key(&key) {
                return Err(self.budget.fail(OpdsError::DuplicateField));
            }
            let value = a.next_value_seed(Seed {
                budget: self.budget,
                depth: self.depth + 1,
            })?;
            values.insert(key, value);
        }
        Ok(Value::Object(values))
    }
}
pub(super) fn decode(body: &[u8], limits: OpdsLimits) -> Result<Value, OpdsError> {
    if body.len() > limits.bytes {
        return Err(OpdsError::LimitExceeded);
    }
    std::str::from_utf8(body).map_err(|_| OpdsError::UnsupportedEncoding)?;
    let mut budget = Budget {
        limits,
        nodes: 0,
        failure: None,
    };
    let mut d = serde_json::Deserializer::from_slice(body);
    let value = Seed {
        budget: &mut budget,
        depth: 1,
    }
    .deserialize(&mut d)
    .and_then(|v| d.end().map(|()| v));
    value.map_err(|_| budget.failure.unwrap_or(OpdsError::InvalidDocument))
}
