package scala {
  trait Any
  trait AnyVal
  trait Product
  trait Serializable

  class Throwable(val msg: String) {
    def getMessage: String = msg
    def printStackTrace(pw: scala.runtime.Writer): Unit = {
      val m = getMessage
      pw.writeStr(if m == null then "java.lang.Throwable\n" else m + "\n")
      pw.flush()
    }
  }
  class Exception(msg: String) extends Throwable(msg)
  class IOException(msg: String) extends Exception(msg)
  class FileNotFoundException(msg: String) extends IOException(msg)
  class InterruptedException(msg: String) extends Exception(msg)
  class ClosedByInterruptException(msg: String) extends Exception(msg)
  class RuntimeException(msg: String) extends Exception(msg)
  class NullPointerException(msg: String) extends RuntimeException(msg)
  class MatchError(text: () => String) extends RuntimeException(null) {
    private lazy val objString: String = text()
    override def getMessage: String = objString
  }
  class IllegalArgumentException(msg: String) extends RuntimeException(msg)
  class NoSuchElementException(msg: String) extends RuntimeException(msg)
  class NegativeArraySizeException(msg: String) extends RuntimeException(msg)
  class UnsupportedOperationException(msg: String) extends RuntimeException(msg)
  class ArithmeticException(msg: String) extends RuntimeException(msg)
  class NumberFormatException(msg: String) extends IllegalArgumentException(msg)
  class IndexOutOfBoundsException(msg: String) extends RuntimeException(msg)
  class ArrayIndexOutOfBoundsException(msg: String) extends IndexOutOfBoundsException(msg)
  class StringIndexOutOfBoundsException(msg: String) extends IndexOutOfBoundsException(msg)
  class Error(msg: String) extends Throwable(msg)
  class AssertionError(msg: String) extends Error(msg)
  class NotImplementedError(msg: String) extends Error(msg)
}

package scala.annotation {
  class tailrec
  class inline
  class targetName(val name: String)
  class implicitNotFound(val msg: String)
}

package scala.util {
  final class NotGiven[+T]
  object NotGiven {
    def value[T]: NotGiven[T] = new NotGiven[T]
  }
}
