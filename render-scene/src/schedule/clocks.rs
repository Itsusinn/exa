use super::*;

impl Manifest {
    /// Validate source observations separately from the compressed 30 Hz replay.
    pub(super) fn check_clocks(&self) -> Result<()> {
        let first = self.frames.first().context("missing first frame")?;
        let mut authority = decimal(&first.authority_tick)?;
        let (sim, clock) = match (self.version, &self.source) {
            (LEGACY_VERSION, None) => (authority, authority),
            (VERSION, Some(source)) => {
                ensure!(
                    (source.a2_version, source.protocol) == (3, 37)
                        && valid_digest(&source.collector_sha256)
                        && source.collector_sha256 != "0".repeat(64)
                        && self.capture != format!("sha256-{}", "0".repeat(64)),
                    "invalid A2 source"
                );
                ensure!(
                    first.frame_tick.as_ref() == Some(&source.sim_tick)
                        && first.clock_sync == source.clock_tick,
                    "inconsistent A2 origins"
                );
                (decimal(&source.sim_tick)?, decimal(&source.clock_tick)?)
            }
            _ => anyhow::bail!("unsupported version or source"),
        };
        let mut previous = None;
        for (tick, f) in self.frames.iter().enumerate() {
            let observed = decimal(&f.authority_tick)?;
            let sync = decimal(&f.clock_sync)?;
            let advance = |start: u64| {
                start
                    .checked_add(tick as u64)
                    .context("replay clock overflow")
            };
            ensure!(
                decimal(&f.sim_tick)? == advance(sim)?
                    && decimal(&f.clock_tick)? == advance(clock)?
                    && observed >= authority
                    && observed >= sync,
                "invalid clock at {tick}"
            );
            authority = observed;
            if self.version == LEGACY_VERSION {
                ensure!(
                    f.frame_tick.is_none(),
                    "unexpected published frame at {tick}"
                );
                continue;
            }
            let published = decimal(f.frame_tick.as_deref().context("missing published frame")?)?;
            ensure!(
                published > 0 && published >= sync,
                "invalid published frame at {tick}"
            );
            if let Some((session, prior, calendar)) = previous {
                ensure!(
                    f.session != session
                        || (published >= prior
                            && sync >= calendar
                            && (published != prior || sync == calendar)),
                    "inconsistent published clock at {tick}"
                );
            }
            previous = Some((f.session, published, sync));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::*;
    use serde_json::{json, Value};

    fn current() -> Manifest {
        let mut m = crate::tests::empty();
        m.version = VERSION;
        m.source = Some(ReplaySource {
            a2_version: 3,
            protocol: 37,
            collector_sha256: sha256(b"collector"),
            sim_tick: "115".into(),
            clock_tick: "110".into(),
        });
        for tick in 0..2 {
            m.frames.push(Frame {
                tick,
                sim_tick: (115 + tick).to_string(),
                clock_tick: (110 + tick).to_string(),
                frame_tick: Some((115 + tick * 10).to_string()),
                clock_sync: (110 + tick * 10).to_string(),
                authority_tick: (111 + tick * 10).to_string(),
                ..sample()
            });
        }
        m
    }

    #[test]
    fn legacy_has_no_source_and_starts_at_authority() -> Result<()> {
        let mut m = crate::tests::empty();
        m.frames.push(sample());
        m.check_clocks()?;
        let v = serde_json::to_value(&m)?;
        assert!(v.get("source").is_none() && v["frames"][0].get("frame_tick").is_none());
        let mut explicit_null = v.clone();
        explicit_null["source"] = Value::Null;
        assert!(serde_json::from_value::<Manifest>(explicit_null).is_err());
        let mut explicit_null = v;
        explicit_null["frames"][0]["frame_tick"] = Value::Null;
        assert!(serde_json::from_value::<Manifest>(explicit_null).is_err());
        m.frames[0].sim_tick = "110".into();
        m.frames[0].clock_tick = "110".into();
        assert!(m.check_clocks().is_err());
        m.frames[0] = sample();
        m.frames[0].frame_tick = Some("111".into());
        assert!(m.check_clocks().is_err());
        Ok(())
    }

    #[test]
    fn source_and_both_timelines_are_mandatory_and_bound() -> Result<()> {
        let data = serde_json::to_value(current())?;
        let accepts =
            |v| serde_json::from_value::<Manifest>(v).is_ok_and(|m| m.check_clocks().is_ok());
        assert!(accepts(data.clone()));
        for (path, wrong) in [
            ("/version", json!(1)),
            ("/version", json!(3)),
            ("/source", Value::Null),
            ("/source/a2_version", json!(2)),
            ("/source/protocol", json!(36)),
            ("/source/collector_sha256", json!("0".repeat(64))),
            ("/source/sim_tick", json!("114")),
            ("/source/clock_tick", json!("111")),
            ("/frames/0/frame_tick", json!("116")),
            ("/frames/0/clock_sync", json!("109")),
            ("/frames/0/sim_tick", json!("111")),
            ("/frames/0/clock_tick", json!("111")),
            ("/frames/1/frame_tick", json!("119")),
            ("/frames/1/clock_sync", json!("122")),
            ("/frames/1/sim_tick", json!("117")),
            ("/frames/1/clock_tick", json!("116")),
            ("/frames/1/authority_tick", json!("119")),
            ("/frames/1/clock_tick", json!("0111")),
        ] {
            let mut v = data.clone();
            *v.pointer_mut(path).unwrap() = wrong;
            assert!(!accepts(v), "{path}");
            let mut v = data.clone();
            let (parent, key) = path.rsplit_once('/').unwrap();
            v.pointer_mut(parent)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(!accepts(v), "missing {path}");
        }
        Ok(())
    }

    #[test]
    fn repeated_samples_must_agree_on_the_published_calendar() -> Result<()> {
        let mut m = current();
        m.frames[1].frame_tick = Some("115".into());
        m.frames[1].clock_sync = "110".into();
        m.check_clocks()?;
        m.frames[1].clock_sync = "111".into();
        assert!(m.check_clocks().is_err());
        Ok(())
    }

    #[test]
    fn reconnect_resets_published_clock_only() -> Result<()> {
        let mut m = current();
        let f = &mut m.frames[1];
        f.frame_tick = Some("10".into());
        f.clock_sync = "8".into();
        assert!(m.check_clocks().is_err());
        m.frames[1].session = 2;
        m.check_clocks()?;
        m.frames[1].authority_tick = "110".into();
        assert!(m.check_clocks().is_err());
        Ok(())
    }

    #[test]
    fn rejects_zero_publication_and_clock_overflow() {
        for start in [0, u64::MAX] {
            let mut m = current();
            m.source.as_mut().unwrap().sim_tick = start.to_string();
            let f = &mut m.frames[0];
            f.sim_tick = start.to_string();
            f.frame_tick = Some(start.to_string());
            if start == 0 {
                m.source.as_mut().unwrap().clock_tick = "0".into();
                f.clock_tick = "0".into();
                f.clock_sync = "0".into();
                m.frames.truncate(1);
                assert!(m.check_clocks().is_err());
            } else {
                assert!(m
                    .check_clocks()
                    .unwrap_err()
                    .to_string()
                    .contains("overflow"));
            }
        }
    }
}
