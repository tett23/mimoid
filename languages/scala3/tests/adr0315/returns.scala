object Main {
  def first(xs: List[Int], n: Int): Int = {
    for i <- xs do { if i > n then return i }
    -1
  }
  def pair(n: Int): (Int, Int) = {
    for
      i <- 1 to n
      j <- i to n
      if i * j == n && i > 1
    do return (i, j)
    (1, n)
  }
  def check(n: Int): String = {
    for i <- 1 to 3 if { if n == i then return "guard " + i; true } do ()
    val xs = for i <- List(1, 2); k = (if i == n - 3 then return "alias" else i) yield k
    "end " + xs
  }
  def main(args: Array[String]): Unit = {
    println(first(List(1, 5, 7), 3))
    println(first(List(1), 3))
    println(pair(12))
    println(pair(7))
    println(check(2))
    println(check(4))
    println(check(9))
    for i <- 1 to 3 do { if i > 1 then return println("two") else println(i) }
    println("no")
  }
}
