use super::*;

/// 正面平面拟合：`dst ≈ s·R_y(θ)·src + t`（x/z 平面内缩放 + 旋转，深度给中位偏移）。
///
/// 返回（scale, θ 度, 平移, rms）。用复数最小二乘：`k = Σ conj(a)·b / Σ|a|²`，
/// 其中 a、b 是去掉质心后的 (x, z)。
pub fn fit_frontal(pairs: &[(Vec3, Vec3)]) -> Option<(f32, f32, Vec3, f32)> {
    if pairs.len() < 3 {
        return None;
    }
    let n = pairs.len() as f32;
    let mean = |which: bool| -> Vec3 {
        pairs
            .iter()
            .map(|(src, dst)| if which { *src } else { *dst })
            .sum::<Vec3>()
            / n
    };
    let mu_s = mean(true);
    let mu_d = mean(false);

    let mut num = (0.0_f64, 0.0_f64);
    let mut den = 0.0_f64;
    for (src, dst) in pairs {
        let a = ((src.x - mu_s.x) as f64, (src.z - mu_s.z) as f64);
        let b = ((dst.x - mu_d.x) as f64, (dst.z - mu_d.z) as f64);
        // conj(a)·b
        num.0 += a.0 * b.0 + a.1 * b.1;
        num.1 += a.0 * b.1 - a.1 * b.0;
        den += a.0 * a.0 + a.1 * a.1;
    }
    if den <= 1e-12 {
        return None;
    }
    let k = (num.0 / den, num.1 / den);
    let scale = (k.0 * k.0 + k.1 * k.1).sqrt() as f32;
    let theta = (k.1.atan2(k.0)) as f32;
    let (sin, cos) = theta.sin_cos();

    // 深度偏移取中位数：参考骨网的深度分布与我们不同，均值会被极值带偏。
    let mut depth_offsets: Vec<f32> = pairs
        .iter()
        .map(|(src, dst)| dst.y - scale * src.y)
        .collect();
    depth_offsets.sort_by(|a, b| a.total_cmp(b));
    let depth_offset = depth_offsets[depth_offsets.len() / 2];

    let translation = Vec3::new(
        mu_d.x - scale * (cos * mu_s.x - sin * mu_s.z),
        depth_offset,
        mu_d.z - scale * (sin * mu_s.x + cos * mu_s.z),
    );
    let mut sum_sq = 0.0_f32;
    for (src, dst) in pairs {
        let predicted = Vec3::new(
            scale * (cos * src.x - sin * src.z) + translation.x,
            scale * src.y + translation.y,
            scale * (sin * src.x + cos * src.z) + translation.z,
        );
        sum_sq += predicted.distance_squared(*dst);
    }
    Some((scale, theta.to_degrees(), translation, (sum_sq / n).sqrt()))
}

/// 稳健正面拟合：迭代剔除残差远大于中位数的对应点。
///
/// 参考骨网与参考地标遮罩本身比例就不一致（遮罩宽高比 0.48、骨网 0.38），所以
/// 残差不可能为零；这里只剔「明显不是同一张脸」的离群点，不追求把残差压到 0。
pub fn fit_frontal_robust(pairs: &[(Vec3, Vec3)]) -> Option<(f32, f32, Vec3, f32)> {
    let mut keep: Vec<usize> = (0..pairs.len()).collect();
    let mut best: Option<(f32, f32, Vec3, f32)> = None;
    for _ in 0..4 {
        let subset: Vec<(Vec3, Vec3)> = keep.iter().map(|&index| pairs[index]).collect();
        let (scale, theta_deg, translation, _) = fit_frontal(&subset)?;
        let theta = theta_deg.to_radians();
        let (sin, cos) = theta.sin_cos();
        let residuals: Vec<f32> = pairs
            .iter()
            .map(|(src, dst)| {
                let predicted = Vec3::new(
                    scale * (cos * src.x - sin * src.z) + translation.x,
                    scale * src.y + translation.y,
                    scale * (sin * src.x + cos * src.z) + translation.z,
                );
                predicted.distance(*dst)
            })
            .collect();
        let mut sorted: Vec<f32> = keep.iter().map(|&index| residuals[index]).collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let median = sorted[sorted.len() / 2];
        let cutoff = (median * 3.0).max(1e-6);
        let next: Vec<usize> = keep
            .iter()
            .copied()
            .filter(|&index| residuals[index] <= cutoff)
            .collect();
        let rms = {
            let sum: f32 = keep.iter().map(|&index| residuals[index].powi(2)).sum();
            (sum / keep.len() as f32).sqrt()
        };
        best = Some((scale, theta_deg, translation, rms));
        if next.len() == keep.len() || next.len() < 8 {
            break;
        }
        keep = next;
    }
    best
}

/// 完整 3D 相似拟合（Umeyama + Horn 四元数 + Jacobi 特征分解），`dst ≈ s·R·src + t`。
///
/// **摆骨不用它**——见 [`Similarity`] 的说明：参考骨网的深度比例与本项目地标不一致，
/// 3D 拟合会带出假旋转。保留它是因为「能还原已知变换 / 绝不给反射」这两个性质要
/// 单独测，也方便以后别的资产（比例一致时）直接用。
pub fn fit_similarity_3d(pairs: &[(Vec3, Vec3)]) -> Option<(f32, Quat, Vec3, f32)> {
    if pairs.len() < 3 {
        return None;
    }
    let n = pairs.len() as f32;
    let mean = |which: bool| -> Vec3 {
        pairs
            .iter()
            .map(|(src, dst)| if which { *src } else { *dst })
            .sum::<Vec3>()
            / n
    };
    let mu_s = mean(true);
    let mu_d = mean(false);

    let mut var_s = 0.0_f32;
    let mut var_d = 0.0_f32;
    // 互协方差 M = Σ a·bᵀ
    let mut m = [[0.0_f32; 3]; 3];
    for (src, dst) in pairs {
        let a = *src - mu_s;
        let b = *dst - mu_d;
        var_s += a.length_squared();
        var_d += b.length_squared();
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] += a[r] * b[c];
            }
        }
    }
    if var_s <= 1e-12 {
        return None;
    }
    // 旋转保范，理想拟合下 var_d = s²·var_s。
    let scale = (var_d / var_s).sqrt();

    // Horn 的 4×4 对称矩阵 N，最大特征向量即最优旋转四元数。
    let (sxx, sxy, sxz) = (m[0][0], m[0][1], m[0][2]);
    let (syx, syy, syz) = (m[1][0], m[1][1], m[1][2]);
    let (szx, szy, szz) = (m[2][0], m[2][1], m[2][2]);
    let n_mat = [
        [sxx + syy + szz, syz - szy, szx - sxz, sxy - syx],
        [syz - szy, sxx - syy - szz, sxy + syx, szx + sxz],
        [szx - sxz, sxy + syx, -sxx + syy - szz, syz + szy],
        [sxy - syx, szx + sxz, syz + szy, -sxx - syy + szz],
    ];
    let (values, vectors) = jacobi_eigen_4(n_mat);
    let mut best = 0_usize;
    for (index, value) in values.iter().enumerate() {
        if *value > values[best] {
            best = index;
        }
    }
    let q = Quat::from_xyzw(
        vectors[1][best],
        vectors[2][best],
        vectors[3][best],
        vectors[0][best],
    )
    .normalize();

    let translation = mu_d - q * mu_s * scale;
    let mut sum_sq = 0.0_f32;
    for (src, dst) in pairs {
        let predicted = q * *src * scale + translation;
        sum_sq += predicted.distance_squared(*dst);
    }
    let rms = (sum_sq / n).sqrt();
    Some((scale, q, translation, rms))
}

/// 4×4 实对称矩阵的循环 Jacobi 特征分解，返回（特征值, 列特征向量）。
fn jacobi_eigen_4(mut a: [[f32; 4]; 4]) -> ([f32; 4], [[f32; 4]; 4]) {
    let mut v = [[0.0_f32; 4]; 4];
    for i in 0..4 {
        v[i][i] = 1.0;
    }
    for _ in 0..64 {
        // 找最大非对角元
        let mut p = 0_usize;
        let mut q = 1_usize;
        let mut max = 0.0_f32;
        for i in 0..4 {
            for j in (i + 1)..4 {
                if a[i][j].abs() > max {
                    max = a[i][j].abs();
                    p = i;
                    q = j;
                }
            }
        }
        if max < 1e-12 {
            break;
        }
        let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = if theta >= 0.0 {
            1.0 / (theta + (1.0 + theta * theta).sqrt())
        } else {
            -1.0 / (-theta + (1.0 + theta * theta).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;

        let mut a_new = a;
        for k in 0..4 {
            a_new[k][p] = c * a[k][p] - s * a[k][q];
            a_new[k][q] = s * a[k][p] + c * a[k][q];
        }
        let mut a_next = a_new;
        for k in 0..4 {
            a_next[p][k] = c * a_new[p][k] - s * a_new[q][k];
            a_next[q][k] = s * a_new[p][k] + c * a_new[q][k];
        }
        a = a_next;

        let mut v_new = v;
        for k in 0..4 {
            v_new[k][p] = c * v[k][p] - s * v[k][q];
            v_new[k][q] = s * v[k][p] + c * v[k][q];
        }
        v = v_new;
    }
    ([a[0][0], a[1][1], a[2][2], a[3][3]], v)
}
