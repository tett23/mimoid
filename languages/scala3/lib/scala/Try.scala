package scala.util {
  enum Try[+A] {
    case Success(value: A)
    case Failure(exception: Throwable)

    def isSuccess: Boolean = this match {
      case Success(_) => true
      case Failure(_) => false
    }

    def isFailure: Boolean = this match {
      case Success(_) => false
      case Failure(_) => true
    }

    def get: A = this match {
      case Success(v) => v
      case Failure(e) => throw e
    }

    def getOrElse[B](default: B): B = this match {
      case Success(v) => v
      case Failure(_) => default
    }

    def map[B](f: A => B): Try[B] = this match {
      case Success(v) => Success(f(v))
      case Failure(e) => Failure(e)
    }

    def flatMap[B](f: A => Try[B]): Try[B] = this match {
      case Success(v) => f(v)
      case Failure(e) => Failure(e)
    }

    def foreach[U](f: A => U): Unit = this match {
      case Success(v) =>
        f(v)
        ()
      case Failure(_) => ()
    }

    def fold[B](fa: Throwable => B, fb: A => B): B = this match {
      case Failure(e) => fa(e)
      case Success(v) => fb(v)
    }

    def toOption: Option[A] = this match {
      case Success(v) => Some(v)
      case Failure(_) => None
    }
  }

  object Try {
    def apply[A](r: => A): Try[A] =
      try Success(r)
      catch {
        case e: Throwable => Failure(e)
      }
  }
}
