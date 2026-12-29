fn main() {
    println!("cargo:rerun-if-changed=vendor/bullet/LinearMath");
    println!("cargo:rerun-if-changed=src/loader/bullet_hull.cpp");
    // Blender 5.2.0 build_files/build_environment/cmake/versions.cmake
    // https://gitlab.com/libeigen/eigen commit 8a1083e9bf41b91fdea6546681f806154efdc25a
    // archive SHA256 cc28a84fdec496c6777596350ea805519bf10f717d21044ae6ba3dd562183a26
    println!("cargo:rerun-if-changed=vendor/eigen/Eigen");
    println!("cargo:rerun-if-changed=src/loader/heat_solver.cpp");
    // Blender 5.2.3 intern/dualcon (Remesh SHARP); MEM_guardedalloc.h shim lives in vendor/dualcon.
    println!("cargo:rerun-if-changed=vendor/dualcon");
    println!("cargo:rerun-if-changed=src/arp/dualcon_bridge.cpp");

    // 三个 C++ 静态库彼此独立，库名和目标文件互不冲突；并行编译，避免串行累加。
    // 串行时 Eigen（heat_solver 单文件约 100s）+ dualcon + bullet 会占满整个构建脚本耗时。
    // 注意：vendored Eigen/dualcon 未启用多线程文件内编译，这里只做三个库之间的并行。
    std::thread::scope(|scope| {
        scope.spawn(bullet_hull);
        scope.spawn(heat_solver);
        scope.spawn(dualcon);
    });
}

fn bullet_hull() {
    let bullet = "vendor/bullet/LinearMath";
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
}

fn heat_solver() {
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

fn dualcon() {
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .opt_level(2)
        .include("vendor/eigen")
        .include("vendor/dualcon")
        // Blender builds with unsigned char semantics (signs bitfield is a full byte).
        .flag_if_supported("/J")
        .flag_if_supported("-funsigned-char")
        .define("EIGEN_MPL2_ONLY", None)
        .define("NDEBUG", None)
        .flag_if_supported("/EHsc")
        .flag_if_supported("/bigobj")
        .file("vendor/dualcon/dualcon_c_api.cpp")
        .file("vendor/dualcon/octree.cpp")
        .file("vendor/dualcon/Projections.cpp")
        .file("vendor/dualcon/manifold_table.cpp")
        .file("vendor/dualcon/marching_cubes_table.cpp")
        .file("src/arp/dualcon_bridge.cpp")
        .compile("dualcon");
}
