// Fixture for the native inspector (Phase 3 024). Freestanding: no
// library, so the same source links for x86-64 and AArch64.
namespace shapes {

struct Rect {
    int w;
    int h;
};

int area(const Rect &r) {
    int a = r.w * r.h;
    return a;
}

int classify(int n) {
    switch (n % 4) {
    case 0:
        return 10;
    case 1:
        return 20;
    case 2:
        return 30;
    default:
        return -1;
    }
}

long sum(const int *values, int count) {
    long total = 0;
    for (int i = 0; i < count; i++) {
        total += values[i];
    }
    return total;
}

} // namespace shapes

extern "C" int main() {
    shapes::Rect r{3, 4};
    int values[3] = {1, 2, 3};
    return shapes::area(r) + shapes::classify(7) + (int)shapes::sum(values, 3);
}
