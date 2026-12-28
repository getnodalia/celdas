//! Serde adapters for Celdas workbook payloads.

use serde::{Deserialize, Deserializer, Serializer};

pub use nodalia_base64::{decode_workbook as decode, encode};

pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&encode(v))
}

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    let s = String::deserialize(d)?;
    decode(&s).ok_or_else(|| serde::de::Error::custom("invalid base64"))
}

/// Base64 for byte blobs shared through `Arc` (floating pictures), so copies of a workbook, such as
/// its undo steps, share one payload.
pub mod shared {
    use std::sync::Arc;

    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Arc<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        super::serialize(v, s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<Vec<u8>>, D::Error> {
        super::deserialize(d).map(Arc::new)
    }
}

/// Base64 for optional shared byte blobs (VBA projects): `null`/missing stays `None`.
pub mod opt {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<Arc<Vec<u8>>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(data) => s.serialize_str(&super::encode(data)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<Vec<u8>>>, D::Error> {
        let s = Option::<String>::deserialize(d)?;
        match s {
            None => Ok(None),
            Some(s) => super::decode(&s).map(|v| Some(Arc::new(v))).ok_or_else(|| serde::de::Error::custom("invalid base64")),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        for data in [&b""[..], b"a", b"ab", b"abc", b"hello world", &[0, 255, 128, 7]] {
            assert_eq!(super::decode(&super::encode(data)).ok_or("none")?, data);
        }
        assert_eq!(super::encode(b"Man"), "TWFu");
        Ok(())
    }

    #[test]
    fn shared_images_and_optional_projects_preserve_the_wire_format() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::Arc;
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Blobs {
            #[serde(with = "super::shared")]
            image: Arc<Vec<u8>>,
            #[serde(default, with = "super::opt")]
            project: Option<Arc<Vec<u8>>>,
        }
        let old: Blobs = serde_json::from_str(r#"{"image":"Y=W\tJjZ","project":"+/8"}"#)?;
        assert_eq!(serde_json::to_string(&old)?, r#"{"image":"YWJj","project":"+/8="}"#);
        for source in [r#"{"image":""}"#, r#"{"image":"","project":null}"#] {
            let item: Blobs = serde_json::from_str(source)?;
            assert!(item.image.is_empty() && item.project.is_none());
        }
        for source in [r#"{"image":"data:,YWJj"}"#, r#"{"image":"","project":"-_8="}"#] {
            assert!(serde_json::from_str::<Blobs>(source).is_err());
        }
        Ok(())
    }
}
