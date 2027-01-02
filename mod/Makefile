# Builds the 32-bit DLLs with mingw-w64.
#   make        build the DLLs and the tests
#   make measure  also build a recorder that measures itself
#   make test   run the tests with Wine
CXX := i686-w64-mingw32-g++-posix
CXXFLAGS := -O2 -std=c++20 -Wall -Wextra -Werror -Wno-cast-function-type
LDFLAGS := -s -static
B := build
LOADER := src/loader/loader.cpp

all: $(B)/dinput8.dll $(B)/throse_thcrap.dll $(B)/throse.dll $(B)/fake_recorder.dll $(B)/load_test.exe $(B)/loader_test.exe $(B)/rows_test.exe $(B)/th11_replay_test.exe \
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
	$(CXX) $(CXXFLAGS) -municode $(LDFLAGS) -o $@ $(filter %.cpp,$^) $(LIBS)

$(B)/rows_test.exe: src/recorder/rows.cpp src/recorder/ecl.cpp src/recorder/runs.cpp src/recorder/replay.cpp src/recorder/sender.cpp src/recorder/thprac.cpp src/recorder/writer.cpp
$(B)/rows_test.exe: LIBS := -lbcrypt

$(B)/th11_replay_test.exe: src/recorder/th11_replay.cpp src/recorder/replay.cpp
# It needs the addresses of the game.
$(B)/th11_replay_test.exe: LIBS := -Wl,--image-base,0x400000,--disable-dynamicbase

# The recorder with measurements (src/recorder/measure.h). In its own folder, because it must never be distributed.
# The other files are copied, so that `scenarios/run.py --build build/measure` can use it.
measure: all
	@mkdir -p $(B)/measure
	$(CXX) $(CXXFLAGS) -DTHROSE_MEASURE -shared $(LDFLAGS) -o $(B)/measure/throse.dll $(wildcard src/recorder/*.cpp) -lbcrypt
	cp -r $(B)/dinput8.dll $(B)/scenario $(B)/measure/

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
	wine $(B)/rows_test.exe
	wine $(B)/th11_replay_test.exe

clean:
	rm -rf $(B)

.PHONY: all measure test clean
