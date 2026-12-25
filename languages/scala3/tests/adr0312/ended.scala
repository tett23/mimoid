object Main {
  def id(n: Int): Int = n
  def main(args: Array[String]): Unit = {
    println(1)
    val unused = 7 / id(0)
    println(2)
  }
}
