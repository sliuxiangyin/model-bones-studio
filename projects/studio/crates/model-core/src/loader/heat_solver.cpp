#include <Eigen/Sparse>
#include <vector>
#include <Eigen/LU>
#include <Eigen/SparseQR>
#include <Eigen/SVD>

extern "C" int face_svd3(const float *src, float *u, float *s, float *v) noexcept {
    try {
        using namespace Eigen;
        JacobiSVD<MatrixXf, NoQRPreconditioner> svd(
            Map<const MatrixXf>(src, 3, 3), ComputeThinU | ComputeThinV);
        if (svd.info() != Success) return 0;
        Map<MatrixXf>(u, 3, 3) = svd.matrixU();
        Map<VectorXf>(s, 3) = svd.singularValues();
        Map<MatrixXf>(v, 3, 3) = svd.matrixV();
        return 1;
    } catch (...) { return 0; }
}

// Blender intern/eigen/intern/matrix.cc, EIG_invert_m4_m4.
extern "C" int face_inverse_m4(const float *src, float *dst) noexcept {
    Eigen::Map<const Eigen::Matrix4f> matrix(src);
    Eigen::Matrix4f result;
    bool ok = false;
    matrix.computeInverseWithCheck(result, ok, 0.0f);
    if (!ok) return 0;
    Eigen::Map<Eigen::Matrix4f> output(dst);
    output = result;
    return 1;
}

// Blender intern/eigen/intern/linear_solver.cc, least-squares branch.
extern "C" int face_heat_solve(int n, int bones, int count, const int *rows,
                               const int *cols, const double *values, double *rhs) noexcept {
    try {
        using Matrix = Eigen::SparseMatrix<double, Eigen::ColMajor>;
        std::vector<Eigen::Triplet<double>> entries;
        entries.reserve(count);
        for (int i = 0; i < count; ++i) entries.emplace_back(rows[i], cols[i], values[i]);
        Matrix m(n,n);
        m.setFromTriplets(entries.begin(), entries.end());
        Matrix normal = m.transpose() * m;
        Eigen::SparseLU<Matrix> lu;
        lu.compute(normal);
        if (lu.info() == Eigen::Success) {
            for (int i = 0; i < bones; ++i) {
                Eigen::Map<Eigen::VectorXd> b(rhs + size_t(i) * n, n);
                Eigen::VectorXd mtb = m.transpose() * b;
                b = lu.solve(mtb);
                if (lu.info() != Eigen::Success || !b.allFinite()) return 2;
            }
            return 0;
        }
        // Extremely small isolated triangles make M^T M ill-conditioned enough that
        // SparseLU can reject a pivot depending on vertex order. QR solves the same
        // least-squares system without squaring the condition number.
        Eigen::SparseQR<Matrix, Eigen::COLAMDOrdering<int>> qr;
        qr.compute(m);
        if (qr.info() != Eigen::Success) return 1;
        for (int i = 0; i < bones; ++i) {
            Eigen::Map<Eigen::VectorXd> b(rhs + size_t(i) * n, n);
            b = qr.solve(b);
            if (qr.info() != Eigen::Success || !b.allFinite()) return 2;
        }
        return 0;
    } catch (...) { return 3; }
}
