// Made so that a stack is followed by its tables only: no frame pointers, a
// function inside another, a call of itself, a second thread, no libraries.
typedef unsigned long word;
struct kettle { int litres; };
static struct kettle *volatile broken = (struct kettle *)0x10;
static volatile int ready;
static __attribute__((noinline)) int pour(struct kettle *k) { return k->litres; }
static inline __attribute__((always_inline)) int brew(struct kettle *k) { return pour(k) + 1; }
static __attribute__((noinline)) int serve(int cups) {
  if (cups == 0)
    return brew(broken);
  return serve(cups - 1) + cups;
}
static __attribute__((noinline)) void wait_for_guests(void) {
  word time[2] = {60, 0};
  ready = 1;
  word r;
  __asm__ volatile("syscall" : "=a"(r) : "0"(35), "D"(time), "S"(0) : "rcx", "r11", "memory");
}
static __attribute__((noinline, used)) void guests(void) {
  wait_for_guests();
  ready = 2;
}
static char stack[16384] __attribute__((aligned(16)));
__attribute__((noinline)) int shop(void) {
  const word flags = 0x50f00; // a thread
  __asm__ volatile("syscall\n test %%eax,%%eax\n jnz 1f\n .cfi_remember_state\n .cfi_undefined rip\n call guests\n ud2\n .cfi_restore_state\n1:"
                   : : "a"(56), "D"(flags), "S"(stack + sizeof stack), "d"(0) : "rcx", "r11", "memory");
  while (ready != 1) {}
  return serve(2);
}
__attribute__((naked, noreturn)) void _start(void) {
  __asm__(".cfi_undefined rip\n and $-16,%rsp\n call shop\n ud2");
}
