package scala {
  object Predef {
    def identity[A](x: A): A = x
    def const[A, B](x: A)(y: B): A = x
    def locally[A](x: A): A = x
    def assert(cond: Boolean): Unit =
      if !cond then throw new AssertionError("assertion failed")
    def require(cond: Boolean): Unit =
      if !cond then throw new IllegalArgumentException("requirement failed")
    def assume(cond: Boolean): Unit =
      if !cond then throw new AssertionError("assumption failed")
    def ??? : Unit =
      throw new NotImplementedError("an implementation is missing")
  }
}
