/* Synthetic single-channel firmware for test-vqe.py. No audio devices. */
#include <signal.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static float samples[160];

void *YandexVqeC_Config_CreateFromPreset(const char *preset, void **out) {
    (void)preset;
    *out = samples;
    return NULL;
}
void YandexVqeC_Config_Free(void *cfg) {}
uint32_t YandexVqeC_Config_GetMicsCount(void *cfg) { return 1; }
int32_t YandexVqeC_Config_GetSpeakersCount(void *cfg) { return 0; }
uint32_t YandexVqeC_Config_GetInputSamplingRate(void *cfg) { return 16000; }
uint32_t YandexVqeC_Config_GetOutputSamplingRate(void *cfg) { return 16000; }
int32_t YandexVqeC_Config_GetInputChunkSize(void *cfg) { return 160; }
uint32_t YandexVqeC_Config_GetProcessingFrame(void *cfg) { return 160; }

#if defined(TEST_VQE_LEGACY2)
void *YandexVqeC_Create(void *cfg, void **out) {
    *out = cfg;
    return NULL;
}
#elif defined(TEST_VQE_LEGACY3)
void *YandexVqeC_Create(void *cfg, const char *models, void **out) {
    if (!models) raise(SIGSEGV);
    (void)strlen(models);
    *out = cfg;
    return NULL;
}
#elif defined(TEST_VQE_LEGACY4)
void *YandexVqeC_Create(void *cfg, size_t count, const void *kv, void **out) {
    (void)kv;
    if (count > 16) raise(SIGSEGV);
    *out = cfg;
    return NULL;
}
#else
void *YandexVqeC_Create(void *cfg, const char *models, size_t count, const void *kv, void **out) {
    const char *mode = getenv("TEST_VQE_MODE");
    if (mode && !strcmp(mode, "crash")) raise(SIGSEGV);
    if (mode && !strcmp(mode, "hang")) sleep(60);
    *out = cfg;
    return NULL;
}
#endif
void YandexVqeC_Free(void *vqe) {}
void *YandexVqeC_Process(void *vqe, const float *mic, size_t n, const float *spk, size_t ns) {
    if (n != 160) abort();
    memcpy(samples, mic, sizeof(samples));
    return NULL;
}
void *YandexVqeC_GetOutputChannelData(void *vqe, unsigned kind, unsigned idx, const float **p, size_t *n) {
    *p = samples;
    *n = 160;
    return NULL;
}
const char *YandexVqeC_Error_GetMessage(void *error) { return "test error"; }
void YandexVqeC_Error_Free(void *error) {}
