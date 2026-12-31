// Blender 5.2.3 mesh_remesh_voxel.cc, zero adaptivity modifier path.
#include <openvdb/openvdb.h>
#include <openvdb/tools/MeshToVolume.h>
#include <openvdb/tools/VolumeToMesh.h>
#include <cstdint>
#include <vector>

extern "C" int arp_vdb(const float (*xyz)[3], size_t n, const uint32_t (*faces)[3], size_t m,
                       float size, void *out, void (*emit)(void *, const float *, size_t,
                       const uint32_t *, size_t, const uint32_t *, size_t)) noexcept {
    try {
        openvdb::initialize();
        const auto transform = openvdb::math::Transform::createLinearTransform(size);
        std::vector<openvdb::Vec3s> pts(n);
        std::vector<openvdb::Vec3I> indices(m);
        for (size_t i = 0; i < n; ++i) pts[i] = openvdb::Vec3s(xyz[i][0], xyz[i][1], xyz[i][2]);
        for (size_t i = 0; i < m; ++i) indices[i] = openvdb::Vec3I(faces[i][0], faces[i][1], faces[i][2]);
        const auto grid = openvdb::tools::meshToLevelSet<openvdb::FloatGrid>(*transform, pts, indices, 1.f);
        if (!grid) return 1;
        std::vector<openvdb::Vec3s> vertices;
        std::vector<openvdb::Vec4I> quads;
        std::vector<openvdb::Vec3I> tris;
        openvdb::tools::volumeToMesh<openvdb::FloatGrid>(*grid, vertices, tris, quads, 0., 0., false);
        if (vertices.empty() || (tris.empty() && quads.empty())) return 2;
        static_assert(sizeof(openvdb::Vec3s) == 3 * sizeof(float));
        static_assert(sizeof(openvdb::Vec4I) == 4 * sizeof(uint32_t));
        static_assert(sizeof(openvdb::Vec3I) == 3 * sizeof(uint32_t));
        emit(out, vertices[0].asPointer(), vertices.size(),
             quads.empty() ? nullptr : quads[0].asPointer(), quads.size(),
             tris.empty() ? nullptr : tris[0].asPointer(), tris.size());
        return 0;
    } catch (...) { return 3; }
}
