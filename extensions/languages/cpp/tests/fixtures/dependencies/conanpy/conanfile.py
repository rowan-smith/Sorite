from conan import ConanFile


class Shop(ConanFile):
    name = "shop"
    version = "1.0.0"
    settings = "os", "arch", "compiler", "build_type"
    # requires = "zlib/1.3.1" is a comment, not a requirement.
    requires = (
        "fmt/10.2.1",
        "spdlog/1.14.1",
    )
    tool_requires = "cmake/3.30.1"

    def build_requirements(self):
        self.test_requires("gtest/1.15.0")

    def requirements(self):
        if self.settings.os == "Windows":
            self.requires("winflexbison/2.5.25")
        self.requires(f"openssl/{self.version}")
