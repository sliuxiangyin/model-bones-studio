fn main() {
    let bullet = "vendor/bullet/LinearMath";
    println!("cargo:rerun-if-changed={bullet}");
    println!("cargo:rerun-if-changed=src/loader/bullet_hull.cpp");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .opt_level(2)
        .flag_if_supported("/EHsc")
        .include(bullet)
        .file(format!("{bullet}/btAlignedAllocator.cpp"))
        .file(format!("{bullet}/btConvexHullComputer.cpp"))
        .file("src/loader/bullet_hull.cpp")
        .compile("bullet_hull");
    // Blender 5.2.0 build_files/build_environment/cmake/versions.cmake
    // https://gitlab.com/libeigen/eigen commit 8a1083e9bf41b91fdea6546681f806154efdc25a
    // archive SHA256 cc28a84fdec496c6777596350ea805519bf10f717d21044ae6ba3dd562183a26
    println!("cargo:rerun-if-changed=vendor/eigen/Eigen");
    println!("cargo:rerun-if-changed=src/loader/heat_solver.cpp");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .opt_level(2)
        .include("vendor/eigen")
        .define("EIGEN_MPL2_ONLY", None)
        .define("NDEBUG", None)
        .flag_if_supported("/EHsc")
        .flag_if_supported("/bigobj")
        .file("src/loader/heat_solver.cpp")
        .compile("heat_solver");
}
