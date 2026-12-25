trait Named { def name: String; def setName(s: String): Unit }
case class Dog(var name: String, var age: Int) extends Named { def setName(s: String): Unit = { name = s } }
case class Box[T](var item: T, tag: String) { def swap(t: T): T = { val old = item; item = t; old } }
case class Acc(start: Int) { var total: Int = start; var steps: List[Int] = Nil; val label: String = "a" + start
  def add(n: Int): Acc = { total += n; steps = n :: steps; this }
  def count: Int = steps.length
}
case class Temp(var deg: Double, var on: Boolean, var ratio: Double)
case class Own(a: Int) { def copy(b: Int): String = "own " + b }
case class Pair(a: Int, b: Box[Int])
case class Err(var code: Int) extends Exception("e" + code)
class Holder { var box: Box[Int] = Box(1, "h"); var dog: Dog = null }
object Main {
  def say(s: String, n: Int): Int = { println(s); n }
  def loop(d: Dog): Unit = { var i = 0; while (i < 3) { d.age += 1; i += 1 } }
  def main(args: Array[String]): Unit = {
    val d = Dog("rex", 3)
    loop(d); println(d); d.setName("max"); println(d.name)
    val f = (n: Int) => { d.age = d.age + n }
    f(10); f(20); println(d.age)
    d match { case Dog(n, a) if a > 30 => println(n + a); case _ => println("young") }
    val Dog(nm, ag) = d
    d.age = 0; println(nm + ag)
    val b = Box(1, "x"); println(b.swap(5)); println(b.item + 1); println(b)
    val b2 = b.copy(item = "s"); println(b2.item + "!"); println(b2); println(b)
    val b3 = b.copy(tag = "y"); b3.item = 9; println(b.item + b3.item)
    val a = Acc(2); a.add(3).add(4); println(a.total); println(a.steps); println(a.count); println(a.label); println(a)
    val a2 = a.copy(); println(a2.total); println(a2 == a); a2.total = 7; println(a2 == a)
    val t = Temp(1, false, 2.5); t.deg = 3; t.on = true; t.ratio += 1; println(t); println(t.deg / 2); println(t.copy(deg = 4))
    println(Own(1).copy(3))
    val p = Pair(1, Box(2, "in")); p.b.item = 8; println(p); val q = p.copy(a = 5); q.b.item = 1; println(p.b.item)
    val h = new Holder; h.box.item = 4; println(h.box); h.dog = d; h.dog.age = 12; println(d.age); println(h.box.copy(item = 6))
    println(d.copy(age = say("one", 1), name = "n" + say("two", 2)))
    println(d.copy("pos")); println(d.copy("pos", 1))
    try { throw Err(3) } catch { case e: Err => e.code = 4; println(e.code) }
    try { throw Err(3) } catch { case e: Exception => println(e.getMessage) }
    println(Dog("a", 1) == Dog("a", 1)); println(Dog("a", 1) == Dog("a", 2))
    val xs = List(Dog("p", 1), Dog("q", 2)); xs.foreach(x => x.age = x.age * 10); println(xs)
    println(xs.map(x => x.copy(age = 0)))
    val o: Option[Dog] = Some(d); o match { case Some(Dog(n, _)) => println(n); case None => println("none") }
  }
}
