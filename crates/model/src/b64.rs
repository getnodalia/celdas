//! Serde adapters for Celdas workbook payloads.

use serde::{Deserializer, Serializer};

pub use nodalia_base64::{decode_workbook as decode, encode};

pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(&nodalia_base64::display(v))
}

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    struct Payload;

    impl serde::de::Visitor<'_> for Payload {
        type Value = Vec<u8>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("workbook bytes as base64 text")
        }

        fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
            decode(text).ok_or_else(|| E::custom("invalid base64"))
        }
    }

    // Decode directly from the document or the reader's unescape buffer.
    d.deserialize_str(Payload)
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
            Some(data) => super::serialize(data, s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<Vec<u8>>>, D::Error> {
        #[derive(Deserialize)]
        #[serde(transparent)]
        struct Blob(#[serde(deserialize_with = "super::deserialize")] Vec<u8>);

        Ok(Option::<Blob>::deserialize(d)?.map(|blob| Arc::new(blob.0)))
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
        let empty: Blobs = serde_json::from_str(r#"{"image":"","project":""}"#)?;
        assert!(empty.project.is_some_and(|p| p.is_empty()));
        for source in [r#"{"image":""}"#, r#"{"image":"","project":null}"#] {
            let item: Blobs = serde_json::from_str(source)?;
            assert!(item.image.is_empty() && item.project.is_none());
        }
        for source in [r#"{"image":"data:,YWJj"}"#, r#"{"image":"","project":"-_8="}"#, r#"{"image":"","project":4}"#] {
            assert!(serde_json::from_str::<Blobs>(source).is_err());
        }
        let data = Arc::new((0..=255).cycle().take(65_537).collect::<Vec<u8>>());
        let item = Blobs { image: data.clone(), project: Some(data.clone()) };
        let mut writer = Chunked(Vec::new());
        serde_json::to_writer(&mut writer, &item)?;
        let canonical = super::encode(&data);
        assert_eq!(writer.0, format!(r#"{{"image":"{canonical}","project":"{canonical}"}}"#).as_bytes());
        let loaded: Blobs = serde_json::from_reader(writer.0.as_slice())?;
        assert_eq!(loaded.image, data);
        assert_eq!(loaded.project, Some(data));
        Ok(())
    }

    struct Chunked(Vec<u8>);

    impl std::io::Write for Chunked {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            assert!(data.len() <= 1024);
            self.0.extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
}
