//! Read-only garment scan. Build the tree once, refit its bounds per pose.
use super::*;
use model_core::face::parts::PartKind;
use std::collections::HashMap;
type Box3 = (Vec3, Vec3);
fn merge(a: Box3, b: Box3) -> Box3 {
    (a.0.min(b.0), a.1.max(b.1))
}
fn face(m: &Mesh, p: &[Vec3], i: usize) -> Tri {
    m.tri[i].map(|v| p[v as usize])
}
struct Node {
    end: usize,
    leaf: Range<usize>,
}
fn build(tree: &mut Vec<Node>, ids: &mut [usize], start: usize, centers: &[Vec3]) {
    let id = tree.len();
    tree.push(Node {
        end: id + 1,
        leaf: start..start + ids.len(),
    });
    if ids.len() <= 6 {
        return;
    }
    let (lo, hi) = ids
        .iter()
        .map(|&i| (centers[i], centers[i]))
        .reduce(merge)
        .unwrap();
    let d = hi - lo;
    let axis = if d.x >= d.y.max(d.z) {
        0
    } else if d.y >= d.z {
        1
    } else {
        2
    };
    let mid = ids.len() / 2;
    ids.select_nth_unstable_by(mid, |&a, &b| centers[a][axis].total_cmp(&centers[b][axis]));
    let (a, b) = ids.split_at_mut(mid);
    build(tree, a, start, centers);
    build(tree, b, start + mid, centers);
    tree[id].end = tree.len();
    tree[id].leaf = 0..0;
}
struct Tree {
    nodes: Vec<Node>,
    ids: Vec<usize>,
}
impl Tree {
    fn refit(&self, m: &Mesh, p: &[Vec3]) -> Vec<Box3> {
        let mut boxes = vec![(Vec3::ZERO, Vec3::ZERO); self.nodes.len()];
        for (i, node) in self.nodes.iter().enumerate().rev() {
            boxes[i] = if node.leaf.is_empty() {
                merge(boxes[i + 1], boxes[self.nodes[i + 1].end])
            } else {
                self.ids[node.leaf.clone()]
                    .iter()
                    .map(|&j| bounds(face(m, p, j)))
                    .reduce(merge)
                    .unwrap()
            };
        }
        boxes
    }
    fn hit(&self, m: &Mesh, p: &[Vec3], boxes: &[Box3], t: Tri) -> bool {
        let b = bounds(t);
        let mut i = 0;
        while i < self.nodes.len() {
            let node = &self.nodes[i];
            if !overlaps(boxes[i], b) {
                i = node.end;
                continue;
            }
            for &j in &self.ids[node.leaf.clone()] {
                let s = face(m, p, j);
                if overlaps(bounds(s), b) && (pierce(t, s) || pierce(s, t)) {
                    return true;
                }
            }
            i += 1;
        }
        false
    }
}
pub(in crate::backend::validator) struct Scan {
    body: Vec<Range<usize>>,
    cloth: Vec<usize>,
    pending: usize,
}
struct Part {
    index: usize,
    initial: Vec<bool>,
    edges: Vec<(usize, usize, [u32; 2])>,
}
#[derive(Default, Clone, Copy)]
struct Count {
    n: usize,
    sample: [usize; 3],
}
impl Scan {
    pub(in crate::backend::validator) fn new(r: &GpuRenderer, m: &Mesh) -> Self {
        let mut scan = Self {
            body: vec![],
            cloth: vec![],
            pending: 0,
        };
        let mut base = 0;
        let mut parts = m.parts.iter().enumerate().peekable();
        for part in &r.parts {
            let start = base;
            base += part.vertex_count;
            if part.vertex_count == 0 {
                continue;
            }
            let Some(&(index, (_, range, first))) = parts.peek() else {
                break;
            };
            if *first != start {
                continue;
            }
            parts.next();
            if range.is_empty() {
                continue;
            }
            if part.is_body {
                scan.body.push(range.clone());
            } else {
                let classification = r
                    .classifications
                    .iter()
                    .find(|c| c.node == part.node && c.primitive == part.primitive);
                if classification.is_some_and(|c| {
                    c.confirmed && !matches!(c.kind, PartKind::Cloth | PartKind::Unknown)
                }) {
                    continue;
                }
                scan.cloth.push(index);
                scan.pending += usize::from(
                    !classification.is_some_and(|c| c.confirmed && c.kind == PartKind::Cloth),
                );
            }
        }
        scan
    }
    pub(in crate::backend::validator) fn append(
        self,
        m: &Mesh,
        pal: &[JointsUniform],
        cases: &poses::Cases,
        r: &mut Report,
    ) {
        let offset = r.lines.len() - r.poses.len();
        if self.body.is_empty() || self.cloth.is_empty() {
            r.lines
                .insert(offset, "衣物专项未运行 · 缺少已绑定的身体或衣物分类".into());
            return;
        }
        let start = std::time::Instant::now();
        let rest: Vec<_> = m.v.iter().map(|v| v.p).collect();
        let mut ids: Vec<_> = self.body.into_iter().flatten().collect();
        let mut centers = vec![Vec3::ZERO; m.tri.len()];
        let mut used = vec![false; m.v.len()];
        for &i in &ids {
            let [a, b, c] = face(m, &rest, i);
            centers[i] = (a + b + c) / 3.;
            for j in m.tri[i] {
                used[j as usize] = true;
            }
        }
        let mut nodes = vec![];
        build(&mut nodes, &mut ids, 0, &centers);
        let tree = Tree { nodes, ids };
        let boxes = tree.refit(m, &rest);
        let mut parts = vec![];
        let mut initial = 0;
        for index in self.cloth {
            let mut edges = HashMap::new();
            let mut hits = vec![];
            for i in m.parts[index].1.clone() {
                let t = m.tri[i];
                hits.push(tree.hit(m, &rest, &boxes, face(m, &rest, i)));
                for j in 0..3 {
                    used[t[j] as usize] = true;
                    let mut key = [t[j], t[(j + 1) % 3]];
                    key.sort();
                    let entry = edges.entry(key).or_insert((i, i, 0usize));
                    entry.1 = i;
                    entry.2 += 1;
                }
            }
            initial += hits.iter().filter(|&&v| v).count();
            let mut pairs: Vec<_> = edges
                .into_iter()
                .filter_map(|(key, (i, j, n))| {
                    (n == 2 && normal(face(m, &rest, i)).dot(normal(face(m, &rest, j))) > 0.5)
                        .then_some((i, j, key))
                })
                .collect();
            pairs.sort_unstable();
            parts.push(Part {
                index,
                initial: hits,
                edges: pairs,
            });
        }
        let used: Vec<_> = used
            .iter()
            .enumerate()
            .filter_map(|(i, &yes)| yes.then_some(i))
            .collect();
        let evaluate = |pose: &JointsUniform| {
            let mut p = rest.clone();
            for &i in &used {
                p[i] = pose.position(rest[i], m.row(i));
            }
            let boxes = tree.refit(m, &p);
            parts
                .iter()
                .map(|part| {
                    let (_, range, base) = &m.parts[part.index];
                    let mut stat = [Count::default(); 2];
                    for (j, i) in range.clone().enumerate() {
                        if !part.initial[j] && tree.hit(m, &p, &boxes, face(m, &p, i)) {
                            stat[0].n += 1;
                            stat[0].sample = m.tri[i].map(|v| v as usize - base);
                        }
                    }
                    for &(a, b, [x, y]) in &part.edges {
                        if folded(face(m, &p, a), face(m, &p, b)) {
                            stat[1].n += 1;
                            stat[1].sample = [x as usize - base, y as usize - base, 0];
                        }
                    }
                    stat
                })
                .collect::<Vec<_>>()
        };
        let workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get().saturating_sub(1).clamp(1, 6));
        let rows: Vec<_> = std::thread::scope(|scope| {
            let jobs: Vec<_> = pal
                .chunks(pal.len().div_ceil(workers))
                .map(|batch| scope.spawn(|| batch.iter().map(&evaluate).collect::<Vec<_>>()))
                .collect();
            jobs.into_iter()
                .flat_map(|job| job.join().unwrap())
                .collect()
        });
        let mut lines = vec![];
        let mut previews = vec![];
        let mut totals = [0; 2];
        for (j, part) in parts.iter().enumerate() {
            for k in 0..2 {
                let count = rows.iter().filter(|row| row[j][k].n > 0).count();
                if count == 0 {
                    continue;
                }
                totals[k] += 1;
                let (id, peak) = rows
                    .iter()
                    .map(|r| r[j][k])
                    .enumerate()
                    .max_by_key(|(_, c)| c.n)
                    .unwrap();
                let (action, pose) = &cases.list[id];
                let [x, y, z] = peak.sample;
                let label = if k == 0 {
                    format!("新增穿插 · 峰值 {} 面\n示例面顶点 {x}、{y}、{z}", peak.n)
                } else {
                    format!("疑似急折 · 峰值 {} 边\n示例边 {x}–{y}", peak.n)
                };
                lines.push(format!(
                    "{} #{} · {label}\n{action} · 共 {count} 个姿态命中",
                    m.parts[part.index].0, part.index
                ));
                previews.push(pose.clone());
            }
        }
        let elapsed = start.elapsed().as_secs_f32();
        lines.insert(0,format!("衣物专项 · 含待分类挂件 · CPU {elapsed:.2}s\n检测 {} 个网格（{} 个分类待确认）\n静止相交 {initial} 面 · 新增穿插 {} 个网格 · 急折 {} 个网格",parts.len(),self.pending,totals[0],totals[1]));
        r.lines.splice(offset..offset, lines);
        r.poses.splice(0..0, previews);
    }
}
