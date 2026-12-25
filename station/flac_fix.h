/*
 * Прошивки 2024–2025 годов не знают формат звука «flac», а сервер с декабря 2026-го присылает его
 * в настройках (spotterLoggingRareSoundFormat и соседние). SoundFormat::fromString возвращает
 * UNKNOWN, следующая же проверка «type != UNKNOWN» роняет maind: Алиса молчит, часы гаснут.
 *
 * Правим одну инструкцию в памяти процесса: на незнакомый формат функция отвечает OPUS, как и
 * задумано у вызывающего кода. Файлы прошивки не меняются. Функцию узнаём по строке ошибки и по
 * устройству её концовки; не узнали или прошивка уже умеет FLAC — ничего не трогаем.
 */
#ifndef JARVIS_FLAC_FIX_H
#define JARVIS_FLAC_FIX_H

#include <stddef.h>
#include <stdint.h>
#include <string.h>

struct ff_seg {
    uintptr_t vaddr; /* адрес в образе (без базы загрузки) */
    const unsigned char *data;
    size_t size;
    int exec;
};

enum ff_result {
    FF_FOUND = 1,       /* нужна правка, адрес известен */
    FF_NOT_NEEDED = 0,  /* строки ошибки нет или FLAC поддержан */
    FF_UNKNOWN = -1     /* правка нужна, но функция незнакомая */
};

struct ff_patch {
    uintptr_t vaddr;
    unsigned char bytes[4];
    unsigned int len;
};

static uint32_t ff_u16(const unsigned char *p) { return (uint32_t)p[0] | (uint32_t)p[1] << 8; }
static uint32_t ff_u32(const unsigned char *p) { return ff_u16(p) | ff_u16(p + 2) << 16; }

static const unsigned char *ff_mem(const unsigned char *data, size_t size, const char *what, size_t len) {
    const unsigned char *end = data + size;
    while ((size_t)(end - data) >= len) {
        const unsigned char *p = memchr(data, what[0], (size_t)(end - data) - len + 1);
        if (!p) return NULL;
        if (memcmp(p, what, len) == 0) return p;
        data = p + 1;
    }
    return NULL;
}

/* Thumb: ldr rN,[pc,#литерал]; …; add rN,pc — адрес строки `text`? */
static int ff_thumb_ref(const unsigned char *code, size_t size, uintptr_t base, size_t add, uintptr_t text) {
    uint32_t rd = ff_u16(code + add) & 7;
    for (size_t back = 2; back <= 32 && back <= add; back += 2) {
        size_t at = add - back;
        uint32_t op = ff_u16(code + at), offset;
        if ((op & 0xff00) == (0x4800 | rd << 8)) offset = (op & 0xff) * 4;
        else if (op == 0xf8df && back >= 4 && (ff_u16(code + at + 2) >> 12) == rd) offset = ff_u16(code + at + 2) & 0xfff;
        else continue;
        size_t literal = (size_t)(((base + at + 4) & ~(uintptr_t)3) - base) + offset;
        if (literal + 4 > size) return 0;
        return (uint32_t)(ff_u32(code + literal) + (uint32_t)(base + add + 4)) == (uint32_t)text;
    }
    return 0;
}

/* Концовка: movs r0,#0; [выход:] add sp,#…; pop {…,pc}. До неё — «movs r0,#1..2; b выход». */
static int ff_thumb(const struct ff_seg *s, uintptr_t text, struct ff_patch *out) {
    const unsigned char *code = s->data;
    int found = 0;
    for (size_t add = 0; add + 2 <= s->size; add += 2) {
        if ((ff_u16(code + add) & 0xff78) != 0x4478 || !ff_thumb_ref(code, s->size, s->vaddr, add, text)) continue;
        for (size_t at = add + 2; at + 6 <= s->size && at < add + 0x180; at += 2) {
            if (ff_u16(code + at) != 0x2000 || (ff_u16(code + at + 2) & 0xff80) != 0xb000
                || (ff_u16(code + at + 4) & 0xff00) != 0xbd00) continue;
            unsigned int known = 0;
            for (size_t p = add > 0x180 ? add - 0x180 : 0; p < add; p += 2) {
                uint32_t value = ff_u16(code + p), jump = ff_u16(code + p + 2);
                if ((value != 0x2001 && value != 0x2002) || (jump & 0xf800) != 0xe000) continue;
                int32_t delta = (int32_t)((jump & 0x7ff) << 21) >> 20;
                if ((intptr_t)(p + 2 + 4) + delta == (intptr_t)(at + 2)) known |= value & 3;
            }
            if (known != 3) continue;
            found++;
            out->vaddr = s->vaddr + at;
            out->bytes[0] = 0x02;
            out->bytes[1] = 0x20; /* movs r0,#2 — OPUS */
            out->len = 2;
        }
    }
    return found;
}

/* adrp xN,страница; add xN,xN,#смещение — адрес строки `text`? */
static int ff_a64_ref(const unsigned char *code, uintptr_t base, size_t add, uintptr_t text) {
    uint32_t op = ff_u32(code + add);
    if ((op & 0xffc00000) != 0x91000000 || ((op >> 10) & 0xfff) != (text & 0xfff)) return 0;
    uint32_t rn = (op >> 5) & 31;
    for (size_t back = 4; back <= 64 && back <= add; back += 4) {
        uint32_t page = ff_u32(code + add - back);
        if ((page & 0x9f00001f) != (0x90000000 | rn)) continue;
        int64_t delta = (int64_t)((uint64_t)((page >> 5 & 0x7ffff) << 2 | (page >> 29 & 3)) << 43) >> 31;
        return (uint64_t)(((base + add - back) & ~(uintptr_t)0xfff) + delta) == (uint64_t)(text & ~(uintptr_t)0xfff);
    }
    return 0;
}

static int ff_a64_is_two(uint32_t op) { return op == 0x52800040 || op == 0x321f03e0; }

/* Концовка: mov w0,wzr; [выход:] … До неё — «mov w0,#2; b выход». */
static int ff_a64(const struct ff_seg *s, uintptr_t text, struct ff_patch *out) {
    const unsigned char *code = s->data;
    int found = 0;
    for (size_t add = 0; add + 4 <= s->size; add += 4) {
        if (!ff_a64_ref(code, s->vaddr, add, text)) continue;
        for (size_t at = add + 4; at + 4 <= s->size && at < add + 0x200; at += 4) {
            uint32_t zero = ff_u32(code + at);
            if (zero != 0x2a1f03e0 && zero != 0x52800000) continue;
            int known = 0, skip = 0;
            for (size_t p = add > 0x200 ? add - 0x200 : 0; p < add; p += 4) {
                uint32_t op = ff_u32(code + p), jump = ff_u32(code + p + 4);
                if (ff_a64_is_two(op) && (jump & 0xfc000000) == 0x14000000) {
                    int64_t delta = (int32_t)((jump & 0x3ffffff) << 6) >> 4;
                    if ((int64_t)(p + 4) + delta == (int64_t)(at + 4)) known = 1;
                }
                /* журнал ошибок выключен: tbz/cbz w0 перепрыгивает запись прямо к концовке */
                int64_t target = -1;
                if ((op & 0xfff8001f) == 0x36000000) target = (int64_t)p + ((int32_t)((op >> 5 & 0x3fff) << 18) >> 16);
                if ((op & 0xff00001f) == 0x34000000) target = (int64_t)p + ((int32_t)((op >> 5 & 0x7ffff) << 13) >> 11);
                if (target >= 0 && target <= (int64_t)at && target + 16 >= (int64_t)at) skip = 1;
            }
            if (!known || !skip) continue;
            found++;
            out->vaddr = s->vaddr + at;
            out->bytes[0] = 0x40;
            out->bytes[1] = 0x00;
            out->bytes[2] = 0x80;
            out->bytes[3] = 0x52; /* mov w0,#2 — OPUS */
            out->len = 4;
        }
    }
    return found;
}

/* Разобранная вручную сборка: Миди 0.9.1.14.2629069308.20241018, maind MD5 f26f28d53829feebf987e7ce58b1b0a1. */
static int ff_a64_midi_2024(const struct ff_seg *s, uintptr_t text, struct ff_patch *out) {
    const uintptr_t ref = 0x1c21058, skip = 0x1c2102c, zero = 0x1c21100;
    if (s->vaddr > skip || s->vaddr + s->size < zero + 4) return 0;
    if (ff_u32(s->data + (skip - s->vaddr)) != 0x36000660 || ff_u32(s->data + (zero - s->vaddr)) != 0x2a1f03e0) return 0;
    int near = 0;
    for (uintptr_t at = ref - 8; at <= ref + 8; at += 4) near |= ff_a64_ref(s->data, s->vaddr, at - s->vaddr, text);
    if (!near) return 0;
    out->vaddr = zero;
    memcpy(out->bytes, "\x40\x00\x80\x52", 4);
    out->len = 4;
    return 1;
}

/* Станция 3 (Orion) 0.13.1.36.3322101745.20250823, maind MD5 275ade8a0b05795739fb03a14346a56a (#201).
 * Адрес концовки проверен на живой колонке. Самого файла у нас нет, поэтому рядом обязана быть ссылка на строку ошибки. */
static int ff_a64_orion_2025(const struct ff_seg *s, uintptr_t text, struct ff_patch *out) {
    const uintptr_t zero = 0x1d3c354, reach = 0x400;
    if (s->vaddr > zero - reach || s->vaddr + s->size < zero + 4) return 0;
    if (ff_u32(s->data + (zero - s->vaddr)) != 0x2a1f03e0) return 0;
    int near = 0;
    for (uintptr_t at = zero - reach; at < zero; at += 4) near |= ff_a64_ref(s->data, s->vaddr, at - s->vaddr, text);
    if (!near) return 0;
    out->vaddr = zero;
    memcpy(out->bytes, "\x40\x00\x80\x52", 4);
    out->len = 4;
    return 1;
}

static enum ff_result ff_find(const struct ff_seg *segs, int count, int a64, struct ff_patch *out) {
    static const char error[] = "\0 Invalid SoundFormat string value '";
    static const char flac[] = "GstFlacSoundEncoder";
    /* в старых сборках строки лежат в одном сегменте с кодом — смотрим все */
    uintptr_t text = 0;
    for (int i = 0; i < count && !text; i++) {
        const unsigned char *p = ff_mem(segs[i].data, segs[i].size, error, sizeof error - 1);
        if (p) text = segs[i].vaddr + (uintptr_t)(p - segs[i].data) + 1;
    }
    if (!text) return FF_NOT_NEEDED;
    for (int i = 0; i < count; i++)
        if (ff_mem(segs[i].data, segs[i].size, flac, sizeof flac - 1)) return FF_NOT_NEEDED;
    int found = 0;
    for (int i = 0; i < count; i++) {
        if (!segs[i].exec) continue;
        found += a64 ? ff_a64(&segs[i], text, out) : ff_thumb(&segs[i], text, out);
    }
    if (!found && a64)
        for (int i = 0; i < count; i++)
            if (segs[i].exec) found += ff_a64_midi_2024(&segs[i], text, out) + ff_a64_orion_2025(&segs[i], text, out);
    return found == 1 ? FF_FOUND : FF_UNKNOWN;
}

#endif
