template <class T> struct Base { Base(int, const char*) {} };
template <class T> struct Empty : Base<T> {
  Empty(int i);
};
template <class T>
Empty<T>::Empty(int i)
: Base(i, "[x]") {}
template struct Empty<int>;
