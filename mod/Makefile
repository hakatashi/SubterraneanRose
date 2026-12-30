# Builds the 32-bit DLLs with mingw-w64.
#   make        build the DLLs and the test
#   make test   run the test with Wine
CXX := i686-w64-mingw32-g++-posix
CXXFLAGS := -O2 -std=c++20 -Wall -Wextra -Werror -Wno-cast-function-type
LDFLAGS := -s -static
B := build
LOADER := src/loader/loader.cpp

all: $(B)/dinput8.dll $(B)/throse_thcrap.dll $(B)/throse.dll $(B)/load_test.exe

$(B)/dinput8.dll: $(LOADER) src/loader/dinput8_proxy.cpp src/loader/dinput8.def
$(B)/throse_thcrap.dll: $(LOADER) src/loader/thcrap_plugin.cpp src/loader/thcrap_plugin.def
$(B)/throse.dll: $(wildcard src/recorder/*.cpp)
$(B)/%.dll: $(wildcard src/*/*.h) Makefile
	@mkdir -p $(B)
	$(CXX) $(CXXFLAGS) -shared $(LDFLAGS) -o $@ $(filter %.cpp %.def,$^)

$(B)/load_test.exe: tests/load_test.cpp Makefile
	@mkdir -p $(B)
	$(CXX) $(CXXFLAGS) $(LDFLAGS) -o $@ $<

# A private prefix, so that the user's Wine settings are neither used nor changed.
test: all
	WINEPREFIX=$(abspath $(B)/wine) WINEDEBUG=-all wine $(B)/load_test.exe $(B)

clean:
	rm -rf $(B)

.PHONY: all test clean
