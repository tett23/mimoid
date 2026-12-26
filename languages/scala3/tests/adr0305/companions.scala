class Failure2(val xs: List[Int]) extends Exception(s"bad ${Failure2.text(xs)}")
object Failure2 { def text(xs: List[Int]): String = "n" + xs.length }
trait Ast
object Elements {
  case class Select(order: List[Int], v: Int) extends Ast { override def toString: String = s"[$v]" }
  object Select { def apply(order: Int, v: Int): Select = new Select(List(order), v) }
  trait Stage extends Ast { def run(x: Int): Int }
  object Stage {
    val instance = 3
    def make(f: Int => Int): Stage = (x: Int) => f(x) + instance
  }
}
object Main {
  def main(args: Array[String]): Unit = {
    println(new Failure2(List(1, 2)).getMessage)
    println(Elements.Select(1, 2))
    println(Elements.Stage.make(_ + 1).run(3))
  }
}
