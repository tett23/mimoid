package scala {
  sealed trait Option[+A]

  object Option {
    def empty[A]: Option[A] = None
  }

  extension [A](opt: Option[A]) {
    def isEmpty: Boolean = opt match {
      case None => true
      case Some(_) => false
    }
    def isDefined: Boolean = opt match {
      case None => false
      case Some(_) => true
    }
    def nonEmpty: Boolean = opt match {
      case None => false
      case Some(_) => true
    }
    def get: A = opt match {
      case Some(x) => x
      case None => throw new NoSuchElementException("None.get")
    }
    def getOrElse[B >: A](default: => B): B = opt match {
      case Some(x) => x
      case None => default
    }
    def orElse[B >: A](alternative: => Option[B]): Option[B] = opt match {
      case Some(x) => Some(x)
      case None => alternative
    }
    def map[B](f: A => B): Option[B] = opt match {
      case Some(x) => Some(f(x))
      case None => None
    }
    def flatMap[B](f: A => Option[B]): Option[B] = opt match {
      case Some(x) => f(x)
      case None => None
    }
    def filter(p: A => Boolean): Option[A] = opt match {
      case Some(x) => if p(x) then Some(x) else None
      case None => None
    }
    def fold[B](ifEmpty: => B)(f: A => B): B = opt match {
      case Some(x) => f(x)
      case None => ifEmpty
    }
    def foreach[U](f: A => U): Unit = opt match {
      case Some(x) =>
        f(x)
        ()
      case None => ()
    }
    def contains(elem: A): Boolean = opt match {
      case Some(x) => x == elem
      case None => false
    }
    def exists(p: A => Boolean): Boolean = opt match {
      case Some(x) => p(x)
      case None => false
    }
    def forall(p: A => Boolean): Boolean = opt match {
      case Some(x) => p(x)
      case None => true
    }
    def toList: List[A] = opt match {
      case Some(x) => x :: Nil
      case None => Nil
    }
  }
}
