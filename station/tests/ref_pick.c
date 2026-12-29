/* Когда эхоподавлению нужен программный звук вместо канала динамика с карты. */
#define main jarvis_vqe_main
#include "../jarvis_vqe.c"
#undef main

#define TICK 512 /* блок заводской обработки */
#define RATE 48000

static int bad;
static void eq(const char *what, int got, int want) {
    if (got != want) { printf("ref_pick: %s: %d вместо %d\n", what, got, want); bad = 1; }
}

/* Сколько блоков из n получили программный звук. */
static int soft_blocks(ref_pick_t *p, int hw, float level, int n) {
    float pcm[TICK];
    int used = 0;
    for (int i = 0; i < TICK; i++) pcm[i] = i & 1 ? level : -level;
    for (int i = 0; i < n; i++) used += use_soft_ref(p, hw, pcm, TICK, RATE);
    return used;
}

int main(void) {
    const int second = RATE / TICK + 1;

    /* Лайт и Миди: карта отдаёт звук динамика, а программный приходит на 0,1 с раньше. */
    ref_pick_t p = {0};
    eq("начало ответа", soft_blocks(&p, 0, 0.3f, second / 8), 0);
    eq("ответ звучит", soft_blocks(&p, 1, 0.3f, second), 0);
    eq("паузы между словами", soft_blocks(&p, 0, 0.3f, second * 5), 0);

    /* Карта молчит: канала динамика на деле нет. */
    p = (ref_pick_t){0};
    eq("тишина ничего не значит", soft_blocks(&p, 0, 0.0f, second * 5), 0);
    eq("первая секунда звука", soft_blocks(&p, 0, 0.3f, second - 2), 0);
    eq("дальше программный звук", soft_blocks(&p, 0, 0.3f, second * 3) >= second * 3 - 2, 1);
    eq("и в паузах речи", soft_blocks(&p, 0, 0.0f, second), second);
    eq("карта ожила", soft_blocks(&p, 1, 0.3f, 1), 0);
    eq("снова только карта", soft_blocks(&p, 0, 0.3f, second * 3), 0);
    if (!bad) puts("ref_pick: ok");
    return bad;
}
