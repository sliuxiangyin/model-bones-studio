//! Integer-frame shape weights, independent of the editable source controls.
use super::*;

const TRACK_VERSION: u32 = 3;

fn current_version<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<u32, D::Error> {
    let version = u32::deserialize(d)?;
    if version != TRACK_VERSION {
        return Err(serde::de::Error::custom(format!(
            "不支持权重轨道 v{version}，请从已保存的控制器关键帧重新烘焙"
        )));
    }
    Ok(version)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShapeTrack {
    #[serde(deserialize_with = "current_version")]
    version: u32,
    set: ExpressionSet,
    channels: Vec<String>,
    first: u32,
    samples: Vec<Vec<f32>>,
    // Sparse input allocation disambiguates many-to-one drivers. Samples remain authoritative.
    source: BTreeMap<u32, Key>,
    objects: BTreeMap<String, ObjectTrack>,
}

/// Unchanged channels share the master curve. Overrides are dense by frame.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ObjectTrack {
    enabled: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    overrides: BTreeMap<String, Vec<f32>>,
}

pub type TrackTargets = BTreeMap<String, bool>;

fn validate_masks(keys: &BTreeMap<u32, Key>, targets: &TrackTargets) -> Result<bool> {
    let mut keyed = true;
    for (&frame, key) in keys {
        if let Some(mask) = &key.target_mask {
            for name in mask {
                ensure!(
                    targets.contains_key(name),
                    "第 {frame} 帧的目标 {name} 不属于当前模型"
                );
            }
        } else {
            keyed = false;
        }
    }
    Ok(keyed)
}

impl ShapeTrack {
    fn validate_objects(&self, targets: &TrackTargets) -> Result<()> {
        let keyed = validate_masks(&self.source, targets)?;
        ensure!(
            keyed || targets.values().any(|&active| active),
            "没有启用的烘焙对象"
        );
        ensure!(
            !self.objects.is_empty() && self.objects.keys().eq(targets.keys()),
            "烘焙对象与当前模型不匹配"
        );
        for (name, obj) in &self.objects {
            ensure!(
                keyed || obj.enabled == targets[name],
                "{name} 驱动状态已改变，请恢复后再反烘焙"
            );
            for (channel, values) in &obj.overrides {
                let i = self
                    .channels
                    .iter()
                    .position(|n| n == channel)
                    .with_context(|| format!("{name} 通道 {channel} 不存在"))?;
                ensure!(
                    values.len() == self.samples.len(),
                    "{name} 的 {channel} 帧数不匹配"
                );
                for (j, (&value, row)) in values.iter().zip(&self.samples).enumerate() {
                    let frame = self.first + j as u32;
                    let active = self
                        .source
                        .range(..=frame)
                        .next_back()
                        .and_then(|(_, k)| k.target_mask.as_ref())
                        .map_or(obj.enabled, |mask| !mask.contains(name));
                    let expected = if active {
                        *row.get(i).context("缺少主轨道通道")?
                    } else {
                        0.
                    };
                    ensure!(
                        (value - expected).abs() <= 1e-5,
                        "第 {} 帧 {name} 的 {channel} 与共享控制器冲突",
                        self.first as u64 + j as u64
                    );
                }
            }
        }
        Ok(())
    }
}

impl ControlClip {
    /// Evaluate the local axes before applying nonlinear drivers at every frame.
    pub fn bake_track(&self) -> Result<Vec<u8>> {
        self.bake_targets(&TrackTargets::from([("主体".into(), true)]), |_, _| Ok(()))
    }

    pub fn bake_targets(
        &self,
        targets: &TrackTargets,
        mut progress: impl FnMut(usize, usize) -> Result<()>,
    ) -> Result<Vec<u8>> {
        self.bake_object_curves(targets, BTreeMap::new(), &mut progress)
    }

    /// Per-object samples start at the first control key. Absent curves inherit the master.
    pub fn bake_object_curves(
        &self,
        targets: &TrackTargets,
        mut curves: BTreeMap<String, BTreeMap<String, Vec<f32>>>,
        mut progress: impl FnMut(usize, usize) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let keyed = validate_masks(&self.keys, targets)?;
        ensure!(
            !targets.is_empty() && (keyed || targets.values().any(|&active| active)),
            "没有启用的烘焙对象"
        );
        let (&first, _) = self.keys.first_key_value().context("没有关键帧")?;
        let (&last, _) = self.keys.last_key_value().context("没有关键帧")?;
        ensure!(last - first < 10000, "单次烘焙最多支持 10000 帧");
        let rig = ControlRig::embedded()?;
        let channels = self.names[1..].to_vec();
        let total = (last - first) as usize + 1;
        for (name, object) in &curves {
            ensure!(
                targets.get(name) == Some(&true),
                "对象 {name} 不存在或已停用"
            );
            for (channel, values) in object {
                ensure!(
                    channels.contains(channel)
                        && values.len() == total
                        && values.iter().all(|v| v.is_finite()),
                    "{name} 的 {channel} 通道或采样无效"
                );
            }
        }
        let mut samples: Vec<Vec<f32>> = Vec::with_capacity(total);
        let mut switches: BTreeMap<_, Vec<bool>> = targets
            .keys()
            .map(|name| (name, Vec::with_capacity(total)))
            .collect();
        for frame in first..=last {
            progress(samples.len(), (last - first + 1) as usize)?;
            let c = self
                .sample(frame)
                .with_context(|| format!("第 {frame} 帧"))?;
            for (&name, flags) in &mut switches {
                flags.push(
                    c.target_mask
                        .as_ref()
                        .map_or(targets[name], |mask| !mask.contains(name)),
                );
            }
            samples.push(
                channels
                    .iter()
                    .map(|n| rig.weight(&c, n))
                    .collect::<Result<_>>()?,
            );
        }
        // Only materialize channels that differ from the object's static default.
        for (name, flags) in switches {
            if flags.iter().all(|v| *v == targets[name]) {
                continue;
            }
            let object = curves.entry(name.clone()).or_default();
            for (i, channel) in channels.iter().enumerate() {
                if flags
                    .iter()
                    .zip(&samples)
                    .any(|(&on, row)| on != targets[name] && row[i] != 0.)
                {
                    object.entry(channel.clone()).or_insert_with(|| {
                        flags
                            .iter()
                            .zip(&samples)
                            .map(|(&on, row)| if on { row[i] } else { 0. })
                            .collect()
                    });
                }
            }
        }
        Ok(serde_json::to_vec(&ShapeTrack {
            version: TRACK_VERSION,
            objects: targets
                .iter()
                .map(|(name, &enabled)| {
                    (
                        name.clone(),
                        ObjectTrack {
                            enabled,
                            overrides: curves.remove(name).unwrap_or_default(),
                        },
                    )
                })
                .collect(),
            source: self.keys.clone(),
            set: self.set,
            channels,
            first,
            samples,
        })?)
    }

    pub fn inverse_track(bytes: &[u8], set: ExpressionSet, names: &[String]) -> Result<Self> {
        Self::inverse_targets(
            bytes,
            set,
            names,
            &TrackTargets::from([("主体".into(), true)]),
            |_, _| Ok(()),
        )
    }

    pub fn inverse_targets(
        bytes: &[u8],
        set: ExpressionSet,
        names: &[String],
        targets: &TrackTargets,
        mut progress: impl FnMut(usize, usize) -> Result<()>,
    ) -> Result<Self> {
        let mut out = Self::new(set, names)?;
        let track: ShapeTrack = serde_json::from_slice(bytes)?;
        ensure!(
            track.set == set && track.channels == names[1..],
            "形态键轨道版本或通道不匹配"
        );
        ensure!(
            (1..=10000).contains(&track.samples.len()),
            "形态键轨道长度无效"
        );
        let last = track
            .first
            .checked_add((track.samples.len() - 1) as u32)
            .context("帧号溢出")?;
        track.validate_objects(targets)?;
        let mut source = Self::new(set, names)?;
        source.keys = track.source;
        ensure!(
            source.bounds()? == (track.first, last),
            "控制分配与权重时间范围不一致"
        );
        let rig = ControlRig::embedded()?;
        for (frame, weights) in (track.first..=last).zip(&track.samples) {
            progress((frame - track.first) as usize, track.samples.len())?;
            ensure!(
                weights.len() == track.channels.len(),
                "第 {frame} 帧通道数不匹配"
            );
            let c = source
                .sample(frame)
                .with_context(|| format!("第 {frame} 帧无法反烘焙"))?;
            for (n, &w) in track.channels.iter().zip(weights) {
                ensure!(
                    (rig.weight(&c, n)? - w).abs() <= 1e-5,
                    "第 {frame} 帧 {n} 无法还原"
                );
            }
            out.insert(frame, &c)?;
        }
        Ok(out)
    }
}

#[test]
fn current_track_allocation_and_version_guard() -> Result<()> {
    let set = ExpressionSet::Arkit;
    let names = set.channel_names()?;
    let rig = ControlRig::embedded()?;
    let mut clip = ControlClip::new(set, &names)?;
    let mut c = Controls::default();
    clip.insert(3, &c)?;
    let decode = |t: &ShapeTrack| ControlClip::inverse_track(&serde_json::to_vec(t)?, set, &names);
    for version in [1, 2, 4] {
        let bytes = format!(r#"{{"version":{version}}}"#);
        let err = ControlClip::inverse_track(bytes.as_bytes(), set, &names)
            .err()
            .unwrap();
        assert!(err.to_string().contains("重新烘焙"));
    }
    assert!(
        clip.bake_targets(&TrackTargets::new(), |_, _| Ok(()))
            .is_err()
    );
    rig.set(&mut c, "jawOpen", 0.875)?;
    rig.set_gain(&mut c, "jawOpen", 2.)?;
    rig.set_auto_close(&mut c, 0.625)?;
    c.set_gaze_pad([0.75, 0.125])?;
    c.set_eye_offset(true, [0.125, 0., -0.25])?;
    c.set_eye_offset(false, [-0.25, 0., 0.25])?;
    c.set_look_at([0.125, 0., 0., 0.75])?;
    c.gaze_scale = Some([1., 1.25]);
    c.extra.insert("mouthSmileLeft".into(), -0.625);
    clip.insert(7, &c)?;
    let mut track: ShapeTrack = serde_json::from_slice(&clip.bake_track()?)?;
    let inverse = decode(&track)?;
    for f in 3..=7 {
        let a = clip.sample(f)?;
        let b = inverse.sample(f)?;
        assert_eq!(a.gains, b.gains);
        assert_eq!(a.extra, b.extra);
        assert_eq!(a.eye_offsets(), b.eye_offsets());
        assert_eq!(a.gaze_pad(), b.gaze_pad());
        assert_eq!(a.gaze_scale, b.gaze_scale);
        assert_eq!(a.look_at(), b.look_at());
        assert_eq!(rig.auto_close(&a)?, rig.auto_close(&b)?);
    }
    track.samples[1].pop();
    assert!(decode(&track).is_err());
    track.source.clear();
    assert!(decode(&track).is_err());
    Ok(())
}

#[test]
fn multi_object_track_progress_and_validation() -> Result<()> {
    let set = ExpressionSet::Arkit;
    let names = set.channel_names()?;
    let mut clip = ControlClip::new(set, &names)?;
    clip.insert(2, &Controls::default())?;
    let mut c = Controls::default();
    ControlRig::embedded()?.set(&mut c, "jawOpen", 0.5)?;
    clip.insert(6, &c)?;
    let targets = TrackTargets::from([
        ("主体".into(), true),
        ("上牙".into(), true),
        ("舌头".into(), false),
    ]);
    let mut seen = Vec::new();
    let bytes = clip.bake_targets(&targets, |done, total| {
        seen.push((done, total));
        Ok(())
    })?;
    assert_eq!(seen.len(), 5);
    assert_eq!(seen.last().copied(), Some((4, 5)));
    let mut inverse_progress = Vec::new();
    let inverse = ControlClip::inverse_targets(&bytes, set, &names, &targets, |done, total| {
        inverse_progress.push((done, total));
        Ok(())
    })?;
    assert_eq!(inverse.bounds()?, (2, 6));
    assert_eq!(inverse_progress.len(), 5);
    let mut changed: ShapeTrack = serde_json::from_slice(&bytes)?;
    let index = changed
        .channels
        .iter()
        .position(|n| n == "jawOpen")
        .unwrap();
    let mut jaw: Vec<_> = changed.samples.iter().map(|row| row[index]).collect();
    let bake = |name: &str, values: Vec<f32>| {
        clip.bake_object_curves(
            &targets,
            BTreeMap::from([(name.into(), BTreeMap::from([("jawOpen".into(), values)]))]),
            |_, _| Ok(()),
        )
    };
    let reverse =
        |bytes: &[u8]| ControlClip::inverse_targets(bytes, set, &names, &targets, |_, _| Ok(()));
    reverse(&bake("上牙", jaw.clone())?)?;
    assert!(bake("舌头", jaw.clone()).is_err());
    assert!(bake("上牙", vec![f32::NAN; 5]).is_err());
    jaw[2] = 0.95;
    let independent = bake("上牙", jaw.clone())?;
    let saved: ShapeTrack = serde_json::from_slice(&independent)?;
    assert_eq!(saved.objects["上牙"].overrides["jawOpen"], jaw);
    let error = reverse(&independent).err().unwrap().to_string();
    assert!(error.contains("第 4 帧 上牙 的 jawOpen"), "{error}");
    changed.objects.remove("舌头");
    assert!(
        ControlClip::inverse_targets(
            &serde_json::to_vec(&changed)?,
            set,
            &names,
            &targets,
            |_, _| Ok(()),
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn keyed_part_switches_roundtrip() -> Result<()> {
    let set = ExpressionSet::Arkit;
    let names = set.channel_names()?;
    let mut clip = ControlClip::new(set, &names)?;
    let mut c = Controls::default();
    ControlRig::embedded()?.set(&mut c, "jawOpen", 0.75)?;
    c.target_mask = Some(Default::default());
    clip.insert(2, &c)?;
    c.target_mask = Some(std::collections::BTreeSet::from(["下牙".into()]));
    clip.insert(4, &c)?;
    c.target_mask = Some(Default::default());
    clip.insert(6, &c)?;
    let clip = ControlClip::decode(&serde_json::to_vec(&clip)?, set, &names)?;
    let mut targets = TrackTargets::from([("主体".into(), true), ("下牙".into(), true)]);
    let bytes = clip.bake_targets(&targets, |_, _| Ok(()))?;
    let saved: ShapeTrack = serde_json::from_slice(&bytes)?;
    assert_eq!(
        saved.objects["下牙"].overrides["jawOpen"],
        [0.75, 0.75, 0., 0., 0.75]
    );
    assert!(saved.objects["主体"].overrides.is_empty());
    targets.insert("下牙".into(), false);
    let back = ControlClip::inverse_targets(&bytes, set, &names, &targets, |_, _| Ok(()))?;
    for frame in 2..=6 {
        assert_eq!(
            back.sample(frame)?.target_mask.unwrap().contains("下牙"),
            (4..6).contains(&frame)
        );
    }
    targets.remove("下牙");
    assert!(clip.bake_targets(&targets, |_, _| Ok(())).is_err());
    Ok(())
}

#[test]
fn dense_shape_roundtrip() -> Result<()> {
    let rig = ControlRig::embedded()?;
    for set in ExpressionSet::ALL {
        let names: Vec<String> = std::iter::once("neutral".into())
            .chain(set.file()?.timeline().map(|(_, n, _)| n.to_owned()))
            .collect();
        let mut clip = ControlClip::new(set, &names)?;
        let mut c = Controls::for_set(set, &names);
        if set == ExpressionSet::Arkit {
            rig.set(&mut c, "jawLeft", 1.)?;
        }
        clip.insert(1, &c)?;
        rig.set(&mut c, &names[1], 0.75)?;
        if set == ExpressionSet::Arkit {
            rig.set(&mut c, "mouthPucker", -0.75)?;
            rig.set(&mut c, "jawRight", 1.)?;
            rig.set(&mut c, "jawOpen", 1.)?;
            rig.set_auto_close(&mut c, 1.)?;
        }
        clip.insert(17, &c)?;
        let bytes = clip.bake_track()?;
        let inverse = ControlClip::inverse_track(&bytes, set, &names)?;
        assert_eq!(inverse.keys.len(), 17);
        for frame in 1..=17 {
            let a = clip.sample(frame)?;
            let b = inverse.read(frame, false)?;
            for n in &names[1..] {
                assert!((rig.weight(&a, n)? - rig.weight(&b, n)?).abs() <= 1e-5);
            }
        }
        if set == ExpressionSet::Arkit {
            let mid = inverse.sample(9)?;
            for n in ["jawLeft", "jawRight"] {
                assert!(rig.weight(&mid, n)?.abs() <= 1e-5);
            }
            assert!((rig.weight(&mid, "mouthClose")? - 0.125).abs() < 1e-5);
            let mut track: ShapeTrack = serde_json::from_slice(&bytes)?;
            for name in ["jawLeft", "jawRight"] {
                let i = track.channels.iter().position(|n| n == name).unwrap();
                track.samples[8][i] = 1.;
            }
            assert!(ControlClip::inverse_track(&serde_json::to_vec(&track)?, set, &names).is_err());
        }
    }
    Ok(())
}
