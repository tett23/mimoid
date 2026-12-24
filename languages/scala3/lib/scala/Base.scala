package scala {
  trait Any
  trait AnyVal
  trait Product
  trait Serializable

  class Throwable(val msg: String) {
    def getMessage: String = msg
  }
  class Exception(msg: String) extends Throwable(msg)
  class RuntimeException(msg: String) extends Exception(msg)
  class IllegalArgumentException(msg: String) extends RuntimeException(msg)
  class NoSuchElementException(msg: String) extends RuntimeException(msg)
  class NegativeArraySizeException(msg: String) extends RuntimeException(msg)
}

package scala.annotation {
  class tailrec
  class inline
  class targetName(val name: String)
  class implicitNotFound(val msg: String)
}
