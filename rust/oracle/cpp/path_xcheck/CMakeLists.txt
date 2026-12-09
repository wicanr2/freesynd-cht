add_executable(path_xcheck path_xcheck.cpp)
set_target_properties(path_xcheck PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
target_link_libraries(path_xcheck PRIVATE Freesynd::Kernel Freesynd::Engine Freesynd::Utils)
