// How the types of C and C++ lie in memory. Built by
// layout.sh. What the compiler itself says of them is checked below, for
// every target.
struct Empty {};
struct Base {
  virtual int look();
  int id;
};
struct Flags {
  unsigned open : 1;
  unsigned mode : 3;
  unsigned : 4;
  unsigned count : 12;
  char last;
};
namespace shop {
class Tea : public Base, Empty {
public:
  int look() override;
  static int made;
  char kind;
  double price;
  Flags flags;
};
template <class T, int N> struct Box {
  bool full;
  T items[N];
};
} // namespace shop
typedef struct {
  char tag;
  union {
    short s;
    long long l;
  };
  char data[];
} Message;
#pragma pack(push, 1)
struct Packed {
  char a;
  long long b;
};
#pragma pack(pop)
struct alignas(32) Wide {
  void (*call)(int);
  const char *name;
};
enum class Size : unsigned char { Small = 1, Large = 9 };
struct Virtual : virtual Base {
  virtual int of();
  int own;
};
int Base::look() { return id; }
int shop::Tea::look() { return kind; }
int Virtual::of() { return own; }
extern "C" unsigned long long all(shop::Tea *a, shop::Box<int, 3> *b, Message *c, Packed *d, Wide *e, Size f, Virtual *g) {
  return sizeof(*a) + sizeof(*b) + sizeof(*c) + sizeof(*d) + sizeof(*e) + sizeof(f) + sizeof(*g);
}

#define AT(type, field, where) static_assert(__builtin_offsetof(type, field) == where)
#pragma GCC diagnostic ignored "-Winvalid-offsetof"
constexpr int P = sizeof(void *);
static_assert(sizeof(Empty) == 1 && sizeof(Base) == 2 * P);
#if defined(_WIN32)
// There, another type does not go on in the storage of bits.
static_assert(sizeof(Flags) == 8);
AT(Flags, last, 4);
#else
static_assert(sizeof(Flags) == 4);
AT(Flags, last, 3);
#endif
static_assert(sizeof(shop::Box<int, 3>) == 16 && alignof(shop::Box<int, 3>) == 4);
AT(Packed, b, 1);
static_assert(sizeof(Packed) == 9 && alignof(Packed) == 1);
AT(Wide, name, P);
static_assert(sizeof(Wide) == 32 && alignof(Wide) == 32 && sizeof(Size) == 1);
#if defined(__i386__)
AT(Message, l, 4);
AT(Message, data, 12);
AT(shop::Tea, price, 12);
static_assert(sizeof(Message) == 12 && sizeof(shop::Tea) == 24 && sizeof(Virtual) == 16);
#else
AT(Message, l, 8);
AT(Message, data, 16);
AT(shop::Tea, price, 16);
static_assert(sizeof(Message) == 16 && sizeof(shop::Tea) == 32 && sizeof(Virtual) == 32);
#endif
