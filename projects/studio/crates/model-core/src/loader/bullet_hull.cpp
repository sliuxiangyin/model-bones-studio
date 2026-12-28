// Blender extern/bullet2/src/LinearMath (upstream files under vendor/bullet).
// Preserve Bullet face order and original point indices, as bmo_hull.cc does.
#include "btConvexHullComputer.h"
extern "C" int mbs_hull_faces(const float *xyz, int count, int *out, int capacity) noexcept {
    try {
        btConvexHullComputer hull;
        hull.compute(xyz, 3 * sizeof(float), count, 0, 0);
        int written = 0;
        for (int i = 0; i < hull.faces.size(); ++i) {
            const auto *start = &hull.edges[hull.faces[i]];
            const auto *edge = start;
            int first = -1, last = -1;
            do {
                int id = hull.original_vertex_index[edge->getTargetVertex()];
                if (first < 0) {
                    first = id;
                    edge = edge->getNextEdgeOfFace();
                    continue;
                }
                if (last >= 0) {
                    if (written >= capacity) return -1;
                    *out++ = first;
                    *out++ = last;
                    *out++ = id;
                    ++written;
                }
                last = id;
                edge = edge->getNextEdgeOfFace();
            } while (edge != start);
        }
        return written;
    } catch (...) { return -1; }
}
