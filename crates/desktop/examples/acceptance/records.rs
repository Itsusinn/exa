use anyhow::{ensure, Context, Result};
use serde::{
    de::{self, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use std::fmt;
use std::{collections::BTreeSet, fs, io::Write, path::Path};

const PROTOCOL: &str = "2024-11-05";

pub fn start(mut stdin: impl Write, profile: &str) -> Result<()> {
    for request in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":PROTOCOL, "capabilities":{},
            "clientInfo":{"name":"acceptance","version":env!("CARGO_PKG_VERSION")}
        }}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
            "name":"exa_acceptance","arguments":{"profile":profile}
        }}),
    ] {
        writeln!(stdin, "{request}")?;
    }
    Ok(())
}

// The existing evidence log includes stderr diagnostics alongside MCP replies.
pub fn started(log: &str, profile: &str) -> Result<()> {
    let mut replies = log
        .lines()
        .filter(|line| line.trim_start().starts_with('{') && line.contains("\"jsonrpc\""));
    let mut response = |id: u64| -> Result<Value> {
        let row = parse(
            replies
                .next()
                .with_context(|| format!("missing MCP reply {id}"))?,
        )?;
        ensure!(
            row["jsonrpc"] == "2.0" && row["id"] == id && row.get("error").is_none(),
            "invalid MCP reply {id}: {row}"
        );
        Ok(row)
    };
    ensure!(
        response(1)?["result"]["protocolVersion"] == PROTOCOL,
        "wrong MCP version"
    );
    let call = response(2)?;
    ensure!(
        call["result"]["isError"] == false
            && call["result"]["structuredContent"] == json!({"started":true,"profile":profile}),
        "MCP acceptance did not start {profile}: {call}"
    );
    ensure!(replies.next().is_none(), "unexpected MCP reply");
    Ok(())
}

pub fn inventory(dir: &Path, expected: &BTreeSet<String>) -> Result<()> {
    let mut remaining = expected.clone();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("invalid filename"))?;
        ensure!(
            remaining.remove(&name) && entry.file_type()?.is_file() && entry.metadata()?.len() > 0,
            "unexpected, linked or empty file {}",
            path.display()
        );
    }
    ensure!(
        remaining.is_empty(),
        "missing files in {}: {remaining:?}",
        dir.display()
    );
    Ok(())
}

// Value alone silently accepts duplicate keys. Reject them even inside plan and edit.
struct Record(Value);
impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Unique).map(Record)
    }
}
struct Unique;
impl<'de> Visitor<'de> for Unique {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON with unique fields")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut obj = serde_json::Map::new();
        while let Some((k, v)) = map.next_entry::<String, Record>()? {
            if obj.contains_key(&k) {
                return Err(de::Error::custom(format!("duplicate field {k}")));
            }
            obj.insert(k, v.0);
        }
        Ok(Value::Object(obj))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut a = Vec::new();
        while let Some(v) = seq.next_element::<Record>()? {
            a.push(v.0);
        }
        Ok(Value::Array(a))
    }
    fn visit_str<E>(self, s: &str) -> Result<Value, E> {
        Ok(s.into())
    }
    fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
        Ok(b.into())
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_f64<E>(self, n: f64) -> Result<Value, E> {
        // Normalize exactly representable integral IDs.
        Ok(if n.fract() == 0. && n.abs() < (1u64 << 53) as f64 {
            (n as i64).into()
        } else {
            n.into()
        })
    }
}

pub fn parse(s: &str) -> Result<Value> {
    Ok(serde_json::from_str::<Record>(s)?.0)
}

pub fn fields(row: &Value, expected: &Value) -> Result<()> {
    for (k, v) in expected.as_object().context("expected object")? {
        let actual = row.get(k).with_context(|| format!("missing {k}"))?;
        if actual != v {
            if let (Some(a), Some(b)) = (actual.as_array(), v.as_array()) {
                let pos = a
                    .iter()
                    .zip(b)
                    .position(|(x, y)| x != y)
                    .unwrap_or(a.len().min(b.len()));
                anyhow::bail!("{k}[{pos}] expected {:?}, got {:?}", b.get(pos), a.get(pos));
            }
            anyhow::bail!("{k} expected {v}, got {actual}");
        }
    }
    Ok(())
}

pub fn number(row: &Value, k: &str) -> Result<u64> {
    row[k]
        .as_u64()
        .with_context(|| format!("missing or invalid unsigned integer {k}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn require_matching_acceptance_reply() -> Result<()> {
        let (mut reader, writer) = std::io::pipe()?;
        start(writer, "drops")?;
        let input = std::io::read_to_string(&mut reader)?;
        let rows = input.lines().map(parse).collect::<Result<Vec<_>>>()?;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["params"]["protocolVersion"], PROTOCOL);
        assert_eq!(rows[1]["method"], "notifications/initialized");
        assert_eq!(
            rows[2]["params"],
            json!({"name":"exa_acceptance","arguments":{"profile":"drops"}})
        );
        let init = json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":PROTOCOL}});
        let call = json!({"jsonrpc":"2.0","id":2,"result":{"isError":false,"structuredContent":{"started":true,"profile":"drops"}}});
        let log = format!("{init}\n{call}\nGraphics adapter\n");
        started(&log, "drops")?;
        assert!(started(&log, "world").is_err());
        assert!(started(&log.replace("false", "true"), "drops").is_err());
        assert!(started(&log.repeat(2), "drops").is_err());
        Ok(())
    }

    #[test]
    fn missing_unlisted_or_empty_evidence_is_rejected() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!(
                "acceptance-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir_all(&dir).unwrap();
        let files = BTreeSet::from(["expected.png".to_owned()]);
        assert!(inventory(&dir, &files).is_err());
        let file = dir.join("expected.png");
        File::create_new(&file).unwrap();
        assert!(inventory(&dir, &files).is_err());
        fs::write(&file, b"nonempty").unwrap();
        inventory(&dir, &files).unwrap();
        assert!(inventory(&dir, &BTreeSet::new()).is_err());
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn exact_ids_null_and_unique_fields() {
        let expected = json!({"tick":1,"visible":[1,2],"edit":null});
        let ok = parse(r#"{"tick":1.0,"visible":[1.0,2],"edit":null}"#).unwrap();
        fields(&ok, &expected).unwrap();
        for bad in [
            json!({"tick":2,"visible":[1,2],"edit":null}),
            json!({"tick":1,"visible":[2,1],"edit":null}),
            json!({"tick":1,"visible":[1,1],"edit":null}),
            json!({"tick":1,"visible":[1,2]}),
            json!({"tick":1,"visible":[1,2.01],"edit":null}),
        ] {
            assert!(fields(&bad, &expected).is_err());
        }
        assert!(parse(r#"{"plan":{"level":null,"level":null}}"#).is_err());
        assert!(parse(r#"{"plan":"#).is_err());
        assert!(fields(&json!({}), &json!({"close":[]})).is_err());
    }
}
