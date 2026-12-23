enum Tree:
  case Leaf
  case Node(l: Tree, x: Int, r: Tree)
object Options:
  def insert(t: Tree, x: Int, lt: (Int, Int) => Boolean): Tree = t match
    case Tree.Leaf => Tree.Node(Tree.Leaf, x, Tree.Leaf)
    case Tree.Node(l, y, r) =>
      if lt(x, y) then Tree.Node(insert(l, x, lt), y, r)
      else if lt(y, x) then Tree.Node(l, y, insert(r, x, lt))
      else t
  def fold(t: Tree, z: Int, f: (Int, Int) => Int): Int = t match
    case Tree.Leaf => z
    case Tree.Node(l, x, r) => fold(r, f(fold(l, z, f), x), f)
  def check(n: Int): Option[Int] = if n % 7 == 3 then None else Some(n * 2)
  def main(args: Array[String]): Unit =
    var t: Tree = Tree.Leaf
    var s = 7
    var i = 0
    while i < 30000 do
      s = (s * 1103 + 12345) % 65536
      t = insert(t, s, (a: Int, b: Int) => a < b)
      i += 1
    println(fold(t, 0, (a: Int, x: Int) => (a * 3 + x) % 1000003))
    var acc = 0
    i = 0
    while i < 100000 do
      acc = (acc + check(i).map((x: Int) => x + 1).flatMap((x: Int) => check(x)).getOrElse(1)) % 1000003
      i += 1
    println(acc)
