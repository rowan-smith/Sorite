#include <stdio.h>
#define LIMIT 10
#define MAX(a, b) ((a) > (b) ? (a) : (b))

struct order {
    int id;
};

typedef struct order order_t;

enum state { OPEN, CLOSED };

int total(struct order *o);

static int add(int a, int b) {
    return a + b;
}

char *name(void) {
    return "shop";
}
