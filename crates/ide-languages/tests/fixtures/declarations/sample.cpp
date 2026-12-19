namespace shop {

class Order {
public:
    Order(int id);
    int total() const;
    int id;
};

struct Line {
    int quantity;
};

enum class State { Open, Closed };

using Id = long;

int Order::total() const {
    return 0;
}

int add(int a, int b) {
    return a + b;
}

}  // namespace shop
