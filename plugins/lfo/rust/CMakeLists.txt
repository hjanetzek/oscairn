# The Rust LFO (issue #452): built alongside the C++ plugin and checked equal to it by
# oscairn-lfo-differential. For the computer the build runs on only (the differential dlopens both
# .clap modules); a cross build leaves it out.
set(lfo_rust_dir "${CMAKE_CURRENT_SOURCE_DIR}")
set(lfo_rust_target "${CMAKE_BINARY_DIR}/lfo-rust-cargo")
set(lfo_rust_built "${lfo_rust_target}/release/${CMAKE_SHARED_LIBRARY_PREFIX}oscairn_lfo${CMAKE_SHARED_LIBRARY_SUFFIX}")
set(lfo_rust_bundle "${CMAKE_CURRENT_BINARY_DIR}/oscairn-lfo-rust.clap")

add_custom_target(oscairn_lfo_rust ALL
    ${CMAKE_COMMAND} -E env RUSTUP_TOOLCHAIN=${OSCAIRN_RUST_VERSION}
        ${SAMPLEPACK_CARGO} build --release --locked --offline --target-dir "${lfo_rust_target}"
    COMMAND ${CMAKE_COMMAND} -E copy "${lfo_rust_built}" "${lfo_rust_bundle}"
    BYPRODUCTS "${lfo_rust_bundle}"
    WORKING_DIRECTORY "${lfo_rust_dir}"
    COMMENT "cargo build the Rust LFO"
    VERBATIM)

add_executable(oscairn-lfo-differential tests/lfo_differential.cpp)
target_link_libraries(oscairn-lfo-differential PRIVATE oscairn_clap_headers ${CMAKE_DL_LIBS})
add_dependencies(oscairn-lfo-differential oscairn_lfo oscairn_lfo_rust)
add_test(NAME lfo-rust-differential COMMAND oscairn-lfo-differential $<TARGET_FILE:oscairn_lfo> "${lfo_rust_bundle}")
set_tests_properties(lfo-rust-differential PROPERTIES TIMEOUT 120)

add_test(NAME lfo-rust-cargo COMMAND ${CMAKE_COMMAND} -E env RUSTUP_TOOLCHAIN=${OSCAIRN_RUST_VERSION}
    ${SAMPLEPACK_CARGO} test --release --locked --offline --target-dir "${lfo_rust_target}"
    WORKING_DIRECTORY "${lfo_rust_dir}")
set_tests_properties(lfo-rust-cargo PROPERTIES TIMEOUT 300)
