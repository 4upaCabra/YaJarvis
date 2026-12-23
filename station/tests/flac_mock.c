/* Стенд для flac_fix.h: программа с такой же функцией, как в старом maind. Собрать под колонку,
 * назвать maind и запустить с LD_PRELOAD=vqe_tap.so JARVIS_MIC_SOCKET=… и ключом --platformd.
 * Без правки печатает 0 (настоящий maind здесь падает), с правкой — 2. */
#include <stdio.h>

int from_string(int known);
int logged;
void log_error(const char *text) { logged = text[1] == 'I'; }

#if defined(__arm__)
__asm__(".syntax unified\n.thumb\n.text\n.balign 4\n.globl from_string\n.thumb_func\nfrom_string:\n"
        "push {r4,r5,r7,lr}\nsub sp,#0xa8\ncmp r0,#1\nbeq 1f\ncmp r0,#2\nbeq 2f\ncmp r0,#3\nbeq 3f\nb 4f\n"
        "1: movs r0,#1\nb.n 9f\n2: movs r0,#2\nb.n 9f\n3: movs r0,#3\nb.n 9f\n"
        "4: ldr r1,8f\n5: add r1,pc\nmov r0,r1\nbl log_error\nmovs r0,#0\n9: add sp,#0xa8\npop {r4,r5,r7,pc}\n"
        ".balign 4\n8: .long 7f-(5b+4)\n.balign 4\n6: .byte 0\n7: .ascii \" Invalid SoundFormat string value '\"\n.byte 0\n.balign 4\n");
#elif defined(__aarch64__)
__asm__(".section .rodata\n6: .byte 0\n7: .ascii \" Invalid SoundFormat string value '\"\n.byte 0\n"
        ".text\n.balign 4\n.globl from_string\nfrom_string:\n"
        "stp x29,x30,[sp,#-16]!\ncmp w0,#1\nb.eq 1f\ncmp w0,#2\nb.eq 2f\nb 4f\n"
        "1: mov w0,#1\nb 9f\n2: mov w0,#2\nb 9f\n4: mov w0,#1\ntbz w0,#0,5f\nadrp x0,7b\nadd x0,x0,:lo12:7b\nbl log_error\n"
        "5: nop\nnop\nmov w0,wzr\n9: ldp x29,x30,[sp],#16\nret\n");
#endif

int main(void) {
    int one = from_string(1), two = from_string(2), flac = from_string(9);
    printf("%d %d flac=%d logged=%d\n", one, two, flac, logged);
    return 0;
}
