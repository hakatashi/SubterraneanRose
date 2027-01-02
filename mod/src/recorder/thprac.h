#pragma once
#include <stddef.h>
#include <stdint.h>

#include <string>

// The version of the thprac that is loaded into this process, such as "2.3.1.1", or "-" if it is not known.
// It looks at every DLL, so it must not be used on the game thread.
std::string ThpracVersion();

// The same for the version resource of one module. Empty if it does not belong to thprac.
std::string ThpracVersionIn(const uint8_t* resource, size_t size);
