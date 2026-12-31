// Keep Eigen's process-wide blocking configuration private to body binding.
#define Eigen ArpEigen
#include <Eigen/Sparse>
#undef Eigen
#include <vector>
#ifdef _WIN32
#define NOMINMAX
#include <windows.h>
#endif

namespace {
// On hybrid Windows CPUs CPUID reports the cache of the initializing thread.
// Select one consistent performance-core topology without changing affinity.
void configure_blocks() {
#ifdef _WIN32
    DWORD bytes = 0;
    GetLogicalProcessorInformationEx(RelationAll, nullptr, &bytes);
    if (!bytes) return;
    std::vector<unsigned char> data(bytes);
    using Record = SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX;
    if (!GetLogicalProcessorInformationEx(RelationAll, reinterpret_cast<Record*>(data.data()), &bytes)) return;
    GROUP_AFFINITY core{};
    int highest = -1, lowest = 256;
    for (DWORD i = 0; i < bytes;) {
        const auto& rec = *reinterpret_cast<const Record*>(data.data() + i);
        if (rec.Relationship == RelationProcessorCore && rec.Processor.GroupCount) {
            const int rank = rec.Processor.EfficiencyClass;
            lowest = std::min(lowest, rank);
            if (rank > highest) {
                highest = rank;
                core = rec.Processor.GroupMask[0];
            }
        }
        i += rec.Size;
    }
    if (highest <= lowest) return;
    DWORD sizes[3] = {};
    for (DWORD i = 0; i < bytes;) {
        const auto& rec = *reinterpret_cast<const Record*>(data.data() + i);
        if (rec.Relationship == RelationCache) {
            const auto& c = rec.Cache;
            if (c.GroupMask.Group == core.Group && (c.GroupMask.Mask & core.Mask) &&
                (c.Type == CacheData || c.Type == CacheUnified) && c.Level >= 1 && c.Level <= 3)
                sizes[c.Level - 1] = c.CacheSize;
        }
        i += rec.Size;
    }
    if (sizes[0] && sizes[1] && sizes[2])
        ArpEigen::setCpuCacheSizes(sizes[0], sizes[1], sizes[2]);
#endif
}
} // namespace

// Blender intern/eigen/intern/linear_solver.cc, least squares only.
extern "C" int arp_heat_solve(int n, int bones, int count, const int *rows,
                              const int *cols, const double *values, double *rhs) noexcept {
    try {
        static const bool configured = (configure_blocks(), true);
        (void)configured;
        using namespace ArpEigen;
        using Matrix = SparseMatrix<double, ColMajor>;
        std::vector<Triplet<double>> entries;
        entries.reserve(count);
        for (int i = 0; i < count; ++i) entries.emplace_back(rows[i], cols[i], values[i]);
        Matrix m(n, n);
        m.setFromTriplets(entries.begin(), entries.end());
        Matrix normal = m.transpose() * m;
        SparseLU<Matrix> lu;
        lu.compute(normal);
        if (lu.info() != Success) return 1;
        for (int i = 0; i < bones; ++i) {
            Map<VectorXd> column(rhs + size_t(i) * n, n);
            const VectorXd b = column;
            const VectorXd mtb = m.transpose() * b;
            const VectorXd x = lu.solve(mtb);
            if (lu.info() != Success || !x.allFinite()) return 2;
            column = x;
        }
        return 0;
    } catch (...) { return 2; }
}
