package scala {
  enum Either[+A, +B] {
    case Left(value: A)
    case Right(value: B)

    def isLeft: Boolean = this match {
      case Left(_) => true
      case Right(_) => false
    }

    def isRight: Boolean = this match {
      case Left(_) => false
      case Right(_) => true
    }

    def getOrElse[B1](or: => B1): B1 = this match {
      case Right(b) => b
      case Left(_) => or
    }

    def map[B1](f: B => B1): Either[A, B1] = this match {
      case Right(b) => Right(f(b))
      case Left(a) => Left(a)
    }

    def flatMap[A1, B1](f: B => Either[A1, B1]): Either[A1, B1] = this match {
      case Right(b) => f(b)
      case Left(a) => Left(a)
    }

    def foreach[U](f: B => U): Unit = this match {
      case Right(b) =>
        f(b)
        ()
      case Left(_) => ()
    }

    def fold[C](fa: A => C, fb: B => C): C = this match {
      case Left(a) => fa(a)
      case Right(b) => fb(b)
    }

    def swap: Either[B, A] = this match {
      case Left(a) => Right(a)
      case Right(b) => Left(b)
    }

    def toOption: Option[B] = this match {
      case Right(b) => Some(b)
      case Left(_) => None
    }
  }
}
