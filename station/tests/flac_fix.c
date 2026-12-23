/* Поиск места правки в файле maind: flac_fix <maind>…  Печатает результат и адрес; файлы не меняет. */
#include "../flac_fix.h"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    for (int k = 1; k < argc; k++) {
        FILE *f = fopen(argv[k], "rb");
        if (!f) return 1;
        fseek(f, 0, SEEK_END);
        long size = ftell(f);
        rewind(f);
        unsigned char *d = malloc((size_t)size);
        if (!d || fread(d, 1, (size_t)size, f) != (size_t)size) return 1;
        fclose(f);
        int a64 = d[4] == 2;
        struct ff_seg segs[8];
        int n = 0;
        uint32_t phoff = ff_u32(d + (a64 ? 32 : 28)), phsize = a64 ? 56 : 32, count = ff_u16(d + (a64 ? 56 : 44));
        for (uint32_t i = 0; i < count && n < 8; i++) {
            const unsigned char *p = d + phoff + i * phsize;
            uint32_t flags = ff_u32(p + (a64 ? 4 : 24));
            if (ff_u32(p) != 1 || !(flags & 4) || (flags & 2)) continue;
            segs[n].data = d + ff_u32(p + (a64 ? 8 : 4));
            segs[n].vaddr = ff_u32(p + (a64 ? 16 : 8));
            segs[n].size = ff_u32(p + (a64 ? 32 : 16));
            segs[n++].exec = (int)(flags & 1);
        }
        struct ff_patch patch;
        enum ff_result r = ff_find(segs, n, a64, &patch);
        if (r == FF_FOUND) printf("%s: fix at 0x%lx, %u bytes\n", argv[k], (unsigned long)patch.vaddr, patch.len);
        else printf("%s: %s\n", argv[k], r == FF_NOT_NEEDED ? "not needed" : "unknown code");
        free(d);
    }
    return 0;
}
