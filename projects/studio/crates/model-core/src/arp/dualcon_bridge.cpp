/* C ABI bridge around Blender 5.2.3 intern/dualcon. */
#include "dualcon.h"

#include <cstdint>
#include <cstring>
#include <new>
#include <vector>

namespace {
struct OutputMesh {
  std::vector<float> verts;
  std::vector<int> quads;
};

void *alloc_output(int totvert, int totquad)
{
  OutputMesh *out = new OutputMesh();
  out->verts.reserve(static_cast<size_t>(totvert) * 3);
  out->quads.reserve(static_cast<size_t>(totquad) * 4);
  return out;
}

void add_vert(void *output, const float co[3])
{
  OutputMesh *out = static_cast<OutputMesh *>(output);
  out->verts.insert(out->verts.end(), co, co + 3);
}

void add_quad(void *output, const int vert_indices[4])
{
  OutputMesh *out = static_cast<OutputMesh *>(output);
  out->quads.insert(out->quads.end(), vert_indices, vert_indices + 4);
}
}  // namespace

extern "C" void *mbs_dualcon_run(const float *coords,
                                int nverts,
                                const uint32_t *tris,
                                int ntris,
                                const float *bounds_min,
                                const float *bounds_max,
                                int mode,
                                int flags,
                                float threshold,
                                float hermite_num,
                                float scale,
                                int depth)
{
  if (nverts < 3 || ntris < 1) {
    return nullptr;
  }
  DualConInput input;
  std::memset(&input, 0, sizeof(input));
  std::vector<uint32_t> corner_verts(static_cast<size_t>(ntris) * 3);
  std::vector<uint32_t> corner_tris(static_cast<size_t>(ntris) * 3);
  for (size_t i = 0; i < corner_verts.size(); i++) {
    corner_verts[i] = tris[i];
    corner_tris[i] = static_cast<uint32_t>(i);
  }
  input.co = reinterpret_cast<DualConCo>(const_cast<float *>(coords));
  input.co_stride = static_cast<int>(sizeof(float[3]));
  input.totco = nverts;
  input.corner_verts = corner_verts.data();
  input.corner_verts_stride = static_cast<int>(sizeof(uint32_t));
  input.corner_tris = reinterpret_cast<DualConTri>(corner_tris.data());
  input.tri_stride = static_cast<int>(sizeof(uint32_t[3]));
  input.tottri = ntris;
  std::memcpy(input.min, bounds_min, sizeof(float[3]));
  std::memcpy(input.max, bounds_max, sizeof(float[3]));
  return dualcon(&input,
                 alloc_output,
                 add_vert,
                 add_quad,
                 static_cast<DualConFlags>(flags),
                 static_cast<DualConMode>(mode),
                 threshold,
                 hermite_num,
                 scale,
                 depth);
}

extern "C" int mbs_dualcon_vert_count(const void *handle)
{
  return static_cast<int>(static_cast<const OutputMesh *>(handle)->verts.size() / 3);
}

extern "C" int mbs_dualcon_quad_count(const void *handle)
{
  return static_cast<int>(static_cast<const OutputMesh *>(handle)->quads.size() / 4);
}

extern "C" void mbs_dualcon_copy_verts(const void *handle, float *dst)
{
  const OutputMesh *out = static_cast<const OutputMesh *>(handle);
  std::memcpy(dst, out->verts.data(), out->verts.size() * sizeof(float));
}

extern "C" void mbs_dualcon_copy_quads(const void *handle, int *dst)
{
  const OutputMesh *out = static_cast<const OutputMesh *>(handle);
  std::memcpy(dst, out->quads.data(), out->quads.size() * sizeof(int));
}

extern "C" void mbs_dualcon_free(void *handle)
{
  delete static_cast<OutputMesh *>(handle);
}
