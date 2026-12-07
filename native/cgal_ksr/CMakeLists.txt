cmake_minimum_required(VERSION 3.20)
project(cgal_ksr LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(NOT CMAKE_BUILD_TYPE)
    set(CMAKE_BUILD_TYPE Release)
endif()

find_package(CGAL 6.0 REQUIRED)
find_package(Eigen3 REQUIRED)
find_package(Boost REQUIRED COMPONENTS program_options)
find_package(nlohmann_json REQUIRED)

add_executable(cgal_ksr src/main.cpp)
target_link_libraries(cgal_ksr PRIVATE
    CGAL::CGAL
    Eigen3::Eigen
    Boost::program_options
    nlohmann_json::nlohmann_json
)
target_compile_definitions(cgal_ksr PRIVATE CGAL_USE_EIGEN3)
target_compile_options(cgal_ksr PRIVATE -O3 -Wall -Wextra)
