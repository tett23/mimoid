package pk.q {
  case class InPk(n: Int)
  object Ob { case class Deep(n: Int); class Kl { override def toString = "kl" } }
}
case class Top(a: Int, s: String)
sealed trait Sh
case class Ci(r: Double) extends Sh
case object Dot extends Sh
class Plain extends Sh { override def toString = "plain" }
class Sub extends Plain
enum Color { case Red, Green; case Mix(a: Int) }
class Bad { override def toString: String = throw new RuntimeException("no") }
class MyEx(m: String) extends RuntimeException(m)
object Main {
  case class In(x: Int)
  object Mid { case class In2(x: Int) }
  def say(name: String, f: () => Int): Unit =
    println(name + ": " + (try f().toString catch { case e: MatchError => e.getMessage }))
  def g(n: Int): Int = n match { case 1 => 1 }
  def sh(s: Sh): Int = s match { case Ci(9.0) => 1 }
  def gen[T](t: T): Int = t match { case 1 => 1 }
  def main(a: Array[String]): Unit = {
    say("int", () => g(3)); say("ok", () => g(1))
    say("long", () => 3L match { case 1L => 1 })
    say("dbl", () => 1.5 match { case 2.5 => 1 })
    say("chr", () => 'c' match { case 'd' => 1 })
    say("bool", () => true match { case false => 1 })
    say("str", () => "s" match { case "t" => 1 })
    val nul: String = null
    say("null", () => nul match { case s if s == "t" => 1 })
    say("nil", () => (Nil: List[Int]) match { case x :: _ => x })
    say("list", () => List(1, 2) match { case Nil => 1 })
    say("some", () => (Some(1): Option[Int]) match { case None => 1 })
    say("none", () => (None: Option[Int]) match { case Some(x) => x })
    say("t2", () => (1, 2) match { case (3, _) => 1 })
    val p = 1
    say("t2v", () => (p, 'x') match { case (3, _) => 1 })
    say("t2s", () => (1, "a") match { case (3, _) => 1 })
    say("t3", () => (1, 2, 3) match { case (3, _, _) => 1 })
    say("big", () => BigInt(3) match { case n if n == BigInt(4) => 1 })

    say("either", () => (Left(1): Either[Int, String]) match { case Right(_) => 1 })
    say("inpk", () => pk.q.InPk(1) match { case pk.q.InPk(2) => 1 })
    say("deep", () => pk.q.Ob.Deep(1) match { case pk.q.Ob.Deep(2) => 1 })
    say("kl", () => new pk.q.Ob.Kl match { case null => 1 })
    say("top", () => Top(1, "x") match { case Top(2, _) => 1 })
    say("ci", () => sh(Ci(1.0))); say("dot", () => sh(Dot)); say("plain", () => sh(new Plain)); say("sub", () => sh(new Sub))
    say("mix", () => (Color.Mix(1): Color) match { case Color.Red => 1 })
    say("in", () => In(1) match { case In(2) => 1 })
    say("in2", () => Mid.In2(1) match { case Mid.In2(2) => 1 })
    say("bad", () => new Bad match { case null => 1 })
    say("ex", () => new MyEx("m") match { case null => 1 })
    say("rex", () => new RuntimeException("m") match { case null => 1 })
    say("guard", () => p match { case n if n > 5 => 1; case n if n < 0 => 2 })
    say("val", () => { val Some(z) = (None: Option[Int]): @unchecked; z })
    say("valt", () => { val (1, z) = (2, 3): @unchecked; z })
    val f: Int => Int = { case 1 => 1 }
    say("fn", () => f(2))
    say("fn1", () => List(1, 2).map { case 1 => 1 }.sum)
    say("new", () => throw new MatchError("u"))
    say("any", () => try { g(3) } catch { case _ => 77 })
    say("inner", () => try { try g(3) catch { case e: ArithmeticException => 1 } } catch { case e: RuntimeException => 5 })
    println(try { g(3); "?" } catch { case e: Throwable => e.toString })
    println(try gen(2) catch { case _: MatchError => 8 })
    println(for (case (1, b) <- List((1, 2), (3, 4))) yield b)
    try { g(3); println("after") } finally println("fin")
  }
}
