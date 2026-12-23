// A binary tree that takes its order as a function, and a fold that takes a function.
type tree
  Leaf
  Node(l : tree, x : int, r : tree)
fun insert(t : tree, x : int, lt : (int, int) -> bool) : tree
  match t
    Leaf -> Node(Leaf, x, Leaf)
    Node(l, y, r) ->
      if lt(x, y) then Node(insert(l, x, lt), y, r)
      elif lt(y, x) then Node(l, y, insert(r, x, lt))
      else Node(l, y, r)
fun fold(t : tree, z : int, f : (int, int) -> int) : int
  match t
    Leaf -> z
    Node(l, x, r) -> fold(r, f(fold(l, z, f), x), f)
fun build(n : int, s : int, t : tree) : div tree
  if n <= 0 then t else
    val s1 = (s * 1103 + 12345) % 65536
    build(n - 1, s1, insert(t, s1, fn(a, b) a < b))
fun main() : <div,console> ()
  val t = build(30000, 7, Leaf)
  println(fold(t, 0, fn(a, x) (a * 3 + x) % 1000003))
