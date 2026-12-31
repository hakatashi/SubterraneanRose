# Builds the 32-bit DLLs with mingw-w64.
#   make        build the DLLs and the tests
#   make test   run the tests with Wine
CXX := i686-w64-mingw32-g++-posix
CXXFLAGS := -O2 -std=c++20 -Wall -Wextra -Werror -Wno-cast-function-type
LDFLAGS := -s -static
B := build
LOADER := src/loader/loader.cpp

all: $(B)/dinput8.dll $(B)/throse_thcrap.dll $(B)/throse.dll $(B)/fake_recorder.dll $(B)/load_test.exe $(B)/loader_test.exe \
	$(B)/scenario/scenario_driver.dll $(B)/scenario/scenario_launch.exe

$(B)/dinput8.dll: $(LOADER) src/loader/dinput8_proxy.cpp src/loader/dinput8.def
$(B)/throse_thcrap.dll: $(LOADER) src/loader/thcrap_plugin.cpp src/loader/thcrap_plugin.def
$(B)/throse.dll: $(wildcard src/recorder/*.cpp)
$(B)/throse.dll: LIBS := -lbcrypt
$(B)/fake_recorder.dll: tests/fake_recorder.cpp
$(B)/%.dll: $(wildcard src/*/*.h) Makefile
	@mkdir -p $(@D)
	$(CXX) $(CXXFLAGS) -shared $(LDFLAGS) -o $@ $(filter %.cpp %.def,$^) $(LIBS)

$(B)/%.exe: tests/%.cpp $(wildcard src/*/*.h) Makefile
	@mkdir -p $(B)
	$(CXX) $(CXXFLAGS) -municode $(LDFLAGS) -o $@ $(filter %.cpp,$^)

# The automatic play. In its own folder, because it must never be distributed. See scenarios/run.py.
$(B)/scenario/scenario_driver.dll: scenarios/driver.cpp
$(B)/scenario/scenario_launch.exe: scenarios/launch.cpp Makefile
	@mkdir -p $(@D)
	$(CXX) $(CXXFLAGS) -municode $(LDFLAGS) -o $@ $<

# A private prefix, so that the user's Wine settings are neither used nor changed.
# Without the override, Wine loads its own dinput8.dll even if the full path of the proxy is given.
test: export WINEPREFIX := $(abspath $(B)/wine)
test: export WINEDEBUG := -all
test: export WINEDLLOVERRIDES := dinput8=n,b
test: all
	wine $(B)/load_test.exe $(B)
	wine $(B)/loader_test.exe $(B)

clean:
	rm -rf $(B)

.PHONY: all test clean
