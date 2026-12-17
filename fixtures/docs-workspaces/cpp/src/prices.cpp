#include "prices.h"

long with_vat(long net) {
    return net * 12 / 10;
}

long basket_total(const std::vector<Item>& items) {
    long net = 0;
    for (const auto& item : items) {
        net += item.net;
    }
    return with_vat(net);
}

long discounted(long total, long percent) {
    int rounding;
    return total - total * percent / 100;
}
