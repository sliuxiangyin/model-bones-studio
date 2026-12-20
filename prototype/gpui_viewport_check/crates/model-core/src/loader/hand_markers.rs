//! Keep optional hand detections aligned with the editable body markers.
use super::{BodyAnnotation, LandmarkCandidate, restore_body_landmarks};
use crate::{annotation::is_finger_marker, hand_bones::HandJointSet};
use anyhow::Result;
use std::path::Path;

pub(super) fn restore(
    path: &Path,
    signature: u64,
    landmarks: &mut Vec<LandmarkCandidate>,
    hands: &mut Option<HandJointSet>,
) -> Result<()> {
    let body_count = landmarks.len();
    if let Some(set) = hands.as_ref() {
        for (side, hand) in [set.left.as_ref(), set.right.as_ref()]
            .into_iter()
            .enumerate()
        {
            let Some(hand) = hand else { continue };
            for (i, &position) in hand.points[1..].iter().enumerate() {
                let id = crate::annotation::FINGER_CHAINS[side * 5 + i / 4][1 + i % 4];
                landmarks.push(LandmarkCandidate {
                    id,
                    position,
                    auto_position: position,
                    edited: false,
                    confidence: 1.0,
                    confirmed: false,
                });
            }
        }
    }
    restore_body_landmarks(path, signature, landmarks)?;
    if let Some(set) = hands.as_mut() {
        let mut fingers = landmarks[body_count..].iter();
        for hand in [&mut set.left, &mut set.right].into_iter().flatten() {
            for (joint, marker) in hand.points[1..].iter_mut().zip(&mut fingers) {
                *joint = marker.position;
            }
        }
    }
    Ok(())
}

pub(super) fn preserve_missing(target: &Path, data: &mut BodyAnnotation) -> Result<()> {
    if !target.try_exists()? {
        return Ok(());
    }
    let saved: BodyAnnotation = serde_json::from_slice(&std::fs::read(target)?)?;
    if saved.version == data.version && saved.vertex_signature == data.vertex_signature {
        for p in saved.points {
            if (p.edited || p.confirmed)
                && is_finger_marker(&p.id)
                && !data.points.iter().any(|current| current.id == p.id)
            {
                data.points.push(p);
            }
        }
    }
    Ok(())
}
