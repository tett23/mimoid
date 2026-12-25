case class P(var x: Int, y: Int) {
  def bump(): Unit = { x = 5 }
  def add(n: Int): Unit = { x += n }
  def sum: Int = x + y
}
case class Q(a: Int) { var x: Int = 1; val twice: Int = a * 2; def set(n: Int): Unit = { x = n } }
class C { var x: Int = 1; val xs: Array[Int] = new Array[Int](3) }
class DD { val c: C = new C; var p: P = P(1, 2) }
class U { var log: String = ""; def update(i: Int, v: Int): Unit = { log += i + "=" + v + ";" }; def apply(i: Int): Int = i * 10 }
class U2 { def update(i: Int, j: Int, v: String): Unit = println("u2 " + i + j + v) }
class Prop { private var n: Int = 0; def x: Int = n; def x_=(v: Int): Unit = { println("set " + v); n = v * 2 } }
object S { val a: Array[Int] = new Array[Int](3); var n: Int = 0 }
object Main {
  def g(c: C): C = { println("recv"); c }
  def gp(p: P): P = { println("recvp"); p }
  def v(n: Int): Int = { println("rhs " + n); n }
  def idx(n: Int): Int = { println("idx " + n); n }
  def counter(): () => Int = { var n = 0; () => { n += 1; n } }
  def stepper(): Int => Int = { var n = 0; (k: Int) => { n += k; n } }
  def main(args: Array[String]): Unit = {
    val d = new DD
    d.c.x = 5
    println(d.c.x)
    val c = new C
    g(c).x = 5
    println(c.x)
    S.a(1) = 5
    println(S.a(1))
    c.xs(1) = 5
    println(c.xs(1))
    val p = P(1, 2)
    val alias = p
    p.x = 5
    println(p.x); println(alias.x); println(alias); println(p.sum)
    val p2 = P(1, 2); p2.bump(); println(p2.x); p2.add(3); println(p2.x)
    val q = Q(3); println(q.x); q.x = 5; println(q.x); println(q.twice); q.set(8); println(q.x); println(q)
    println(q == Q(3))
    val r = P(1, 2)
    val r2 = r.copy(y = 3)
    println(r2.x); println(r2.y)
    r2.x = 5; r.x = 9
    println(r.x); println(r2.x)
    val r3 = r.copy(); r3.x = 0; println(r); println(r3)
    val q2 = q.copy(a = 10); println(q2.x); println(q2.twice)
    println(gp(r).copy(x = v(4), y = v(6)))
    val got = r match { case P(a, b) => r.x = 77; a + b }
    println(got); println(r.x)
    println(P(1, 2) == P(1, 2)); println(P(1, 2) == P(2, 2))
    val u = new U
    u(3) = 5; u(4) = 6
    println(u.log); println(u(2))
    val u2 = new U2
    u2(1, 2) = "z"
    val pr = new Prop
    pr.x = 21
    println(pr.x)
    g(c).x = v(8)
    g(c).xs(idx(2)) = v(7)
    println(c.xs(2))
    gp(r).x = v(3)
    println(r)
    d.p.x = 40; d.p.x += 2
    println(d.p.x)
    g(c).x += v(1); println(c.x)
    val k = counter(); println(k()); println(k())
    val s = stepper(); println(s(2)); println(s(3))
    println(counter()())
    val thunk = () => println("t"); thunk(); thunk()
    val fs = List(() => 1, () => 2)
    println(fs.head()); println(fs.map(f => f()))
    val m = 6
    val h: () => Int = () => m
    println(h())
    val upd = () => { r.x = r.x + 1 }
    upd(); upd(); println(r.x)
  }
}
