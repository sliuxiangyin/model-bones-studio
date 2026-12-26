//! Line-oriented adapter for offline evaluators. The numerical core has no I/O.
use anyhow::{Context, Result};
use glam::DVec3 as V;
use model_core::face::jaw_calibration::{self as jaw, Landmarks};
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead, Write};
type Point = [f64; 3];
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Grid {
        vertices: Vec<Point>,
        hinges: [Point; 2],
        depth: f64,
    },
    Select {
        vertices: Vec<Point>,
        triangles: Vec<[usize; 3]>,
        base: Vec<Point>,
        poses: Vec<Vec<Point>>,
    },
    Solve {
        pivot: Point,
        angle: f64,
        goal: f64,
    },
    MatchLips {
        step: usize,
        limit: f64,
        target: f64,
    },
    Rigid {
        pivot: Point,
        angle: f64,
        influence: f64,
    },
}
#[derive(Deserialize)]
struct Input {
    marks: [Point; 5],
    #[serde(flatten)]
    request: Request,
}
fn vectors(v: Vec<Point>) -> Vec<V> {
    v.into_iter().map(V::from).collect()
}
fn main() -> Result<()> {
    let mut lines = io::stdin().lock().lines();
    let input: Input = serde_json::from_str(&lines.next().context("missing request")??)?;
    let [chin, lower, left, right, upper] = input.marks.map(V::from);
    let marks = Landmarks {
        chin,
        lower,
        corners: [left, right],
        upper,
    };
    let mut sample = |query: serde_json::Value| -> Result<f64> {
        println!("{}", json!({"sample":query}));
        io::stdout().flush()?;
        Ok(serde_json::from_str(
            &lines.next().context("missing lip gap")??,
        )?)
    };
    let output = match input.request {
        Request::Grid {
            vertices,
            hinges,
            depth,
        } => json!(
            jaw::grid(&vectors(vertices), marks, hinges.map(V::from), depth)?.map(|p| p.to_array())
        ),
        Request::Select {
            vertices,
            triangles,
            base,
            poses,
        } => {
            let poses: Vec<_> = poses.into_iter().map(vectors).collect();
            json!(
                jaw::select(
                    &vectors(vertices),
                    &triangles,
                    marks,
                    &vectors(base),
                    &poses
                )?
                .unwrap_or(0)
            )
        }
        Request::Solve { pivot, angle, goal } => {
            json!(jaw::solve(marks, pivot.into(), angle, goal, |t| sample(
                json!(t)
            ))?)
        }
        Request::MatchLips {
            step,
            limit,
            target,
        } => json!(jaw::match_lips(step, limit, target, |t, gains| sample(
            json!([t, gains])
        ))?),
        Request::Rigid {
            pivot,
            angle,
            influence,
        } => json!(
            jaw::jaw_transform(pivot.into(), angle, influence)?
                .transpose()
                .to_cols_array_2d()
        ),
    };
    println!("{}", json!({"result":output}));
    Ok(())
}
