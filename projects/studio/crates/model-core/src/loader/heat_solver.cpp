#include <Eigen/Sparse>
#include <vector>
#include <future>
#include <thread>
#include <algorithm>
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
                               const int *cols, const double *values, double *rhs, int allow_qr) noexcept {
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
            // Large body binds reuse the read-only factorization. Each worker
            // owns disjoint RHS columns and preserves the scalar solve order.
            const int workers = (!allow_qr && n >= 20000 && bones >= 8)
                ? int(std::clamp(std::thread::hardware_concurrency(), 1u, 4u)) : 1;
            const auto solve = [&](int lane) {
                for (int i = lane; i < bones; i += workers) {
                    Eigen::Map<Eigen::VectorXd> b(rhs + size_t(i) * n, n);
                    Eigen::VectorXd mtb = m.transpose() * b;
                    b = lu.solve(mtb);
                    if (lu.info() != Eigen::Success || !b.allFinite()) return 2;
                }
                return 0;
            };
            std::future<int> jobs[3];
            for (int i = 1; i < workers; ++i)
                jobs[i - 1] = std::async(std::launch::async | std::launch::deferred, solve, i);
            int status = solve(0);
            for (int i = 1; i < workers; ++i) status |= jobs[i - 1].get();
            return status;
        }
        // Blender EIG_linear_solver_solve returns failure here. Only the legacy
        // face path permits the additional QR solve, never ARP body binding.
        if (!allow_qr) return 1;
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
