idf_component_register(SRC_DIRS "." "../../src" INCLUDE_DIRS "../../include" REQUIRES mbedtls)
if(BS_MBEDTLS)
  target_compile_definitions(${COMPONENT_LIB} PRIVATE BS_MBEDTLS)
endif()
