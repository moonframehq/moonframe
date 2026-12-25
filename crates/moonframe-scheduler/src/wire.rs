//! serde_json normally keeps the last duplicate key. Refuse ambiguous plans.
use {
    super::V,
    serde::{
        Deserialize, Deserializer,
        de::{self, MapAccess, SeqAccess, Visitor},
    },
    std::fmt,
};

struct Unique(V);
struct Reader;
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Reader)
    }
}
impl<'de> Visitor<'de> for Reader {
    type Value = Unique;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unambiguous JSON")
    }

    fn visit_unit<E>(self) -> Result<Unique, E> {
        Ok(Unique(V::Null))
    }

    fn visit_str<E>(self, s: &str) -> Result<Unique, E> {
        Ok(Unique(V::from(s)))
    }

    fn visit_bool<E>(self, b: bool) -> Result<Unique, E> {
        Ok(Unique(V::from(b)))
    }

    fn visit_u64<E>(self, n: u64) -> Result<Unique, E> {
        Ok(Unique(V::from(n)))
    }

    fn visit_i64<E>(self, n: i64) -> Result<Unique, E> {
        Ok(Unique(V::from(n)))
    }

    fn visit_f64<E>(self, n: f64) -> Result<Unique, E> {
        // JSON Schema treats 60.0 as an integer.
        if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 {
            return Ok(Unique(V::from(n as i64)));
        }
        Ok(Unique(V::from(n)))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Unique, A::Error> {
        let mut values = vec![];
        while let Some(Unique(value)) = seq.next_element()? {
            values.push(value)
        }
        Ok(Unique(V::Array(values)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Unique, A::Error> {
        let mut values = serde_json::Map::new();
        while let Some((key, Unique(value))) = map.next_entry::<String, Unique>()? {
            if values.insert(key, value).is_some() {
                return Err(de::Error::custom("duplicate key"));
            }
        }
        Ok(Unique(V::Object(values)))
    }
}

pub(super) fn parse(b: &[u8]) -> serde_json::Result<V> {
    serde_json::from_slice::<Unique>(b).map(|u| u.0)
}
