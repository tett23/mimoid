package scala {
  object Predef {
    def identity[A](x: A): A = x
    def const[A, B](x: A)(y: B): A = x
    def locally[A](x: A): A = x
    def assert(cond: Boolean): Unit =
      if !cond then throw "AssertionError"
    def require(cond: Boolean): Unit =
      if !cond then throw "IllegalArgumentException"
    def assume(cond: Boolean): Unit =
      if !cond then throw "AssertionError"
    def ??? : Unit =
      throw "NotImplementedError"
  }
}
