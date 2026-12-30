// Runs an interactive artifact in a process of its own; see src/live.rs.
//
// An app may only start programs from its library folder, and only files named
// lib*.so get there. This one opens the library of the app, which does the work.
#include <dlfcn.h>
#include <stdio.h>

int main(int count, char **args) {
    if (count < 2) return 2;
    void *library = dlopen(args[1], RTLD_NOW);
    if (!library) {
        fprintf(stderr, "%s\n", dlerror());
        return 3;
    }
    void (*host)(void) = (void (*)(void))dlsym(library, "icyteru_host");
    if (!host) return 4;
    host();
    return 0;
}
