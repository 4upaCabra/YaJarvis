/* Поиск места правки в файле maind: flac_fix <maind>…  Печатает результат и адрес; файлы не меняет. */
#include "../flac_fix.h"
#include <stdio.h>
#include <stdlib.h>

/* Сборка Станции 3: файла maind у нас нет, проверяем защиту адреса на собранном вручную куске. */
static int orion(int with_reference) {
    static const char text[] = "\0 Invalid SoundFormat string value '";
    enum { SIZE = 0x2000 };
    const uintptr_t base = 0x1d3b000, zero = 0x1d3c354, page = 0x500000, ref = zero - 0x20;
    unsigned char *code = calloc(1, SIZE);
    if (!code) return 0;
    uint64_t pages = (page - (ref & ~(uintptr_t)0xfff)) >> 12;
    uint32_t adrp = 0x90000000u | (uint32_t)(pages & 3) << 29 | (uint32_t)(pages >> 2 & 0x7ffff) << 5;
    uint32_t ops[] = {adrp, 0x91000000u | 0x101u << 10, 0x2a1f03e0u};
    size_t at[] = {ref - base, ref + 4 - base, zero - base};
    for (int i = with_reference ? 0 : 2; i < 3; i++)
        for (int b = 0; b < 4; b++) code[at[i] + (size_t)b] = (unsigned char)(ops[i] >> (8 * b));
    unsigned char *data = calloc(1, 0x200);
    if (!data) return 0;
    memcpy(data + 0x100, text, sizeof text);
    struct ff_seg segs[] = {{page, data, 0x200, 0}, {base, code, SIZE, 1}};
    struct ff_patch patch;
    int found = ff_find(segs, 2, 1, &patch) == FF_FOUND && patch.vaddr == zero && patch.len == 4 && patch.bytes[0] == 0x40;
    free(code);
    free(data);
    return found;
}

int main(int argc, char **argv) {
    if (!orion(1) || orion(0)) {
        puts("orion: FAIL");
        return 1;
    }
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
