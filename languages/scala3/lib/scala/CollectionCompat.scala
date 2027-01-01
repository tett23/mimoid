package scala.runtime {
  trait JIterator[A] {
    def hasNext(): Boolean
    def next(): A
  }

  trait JIterable[A] {
    def iterator(): JIterator[A]
  }

  trait JEnumeration[A] {
    def hasMoreElements(): Boolean
    def nextElement(): A
  }

  class JList[A](val items: List[A]) extends JIterable[A] {
    def size(): Int = items.length
    def isEmpty(): Boolean = items.isEmpty
    def get(i: Int): A = items(i)
    def iterator(): JIterator[A] = new JListIterator[A](items)
    def toScalaList: List[A] = items
  }

  class JSet[A](val items: List[A]) extends JIterable[A] {
    def size(): Int = items.length
    def isEmpty(): Boolean = items.isEmpty
    def contains(elem: A): Boolean = items.contains(elem)
    def iterator(): JIterator[A] = new JListIterator[A](items)
    def toScalaList: List[A] = items
  }

  class JListIterator[A](private var cur: List[A]) extends JIterator[A] {
    def hasNext(): Boolean = cur match {
      case Nil => false
      case _ :: _ => true
    }
    def next(): A = cur match {
      case Nil => throw new NoSuchElementException("next on empty iterator")
      case h :: t =>
        cur = t
        h
    }
  }

  class JIteratorAsScala[A](val self: JIterator[A]) extends scala.collection.Iterator[A] {
    def hasNext: Boolean = self.hasNext()
    def next(): A = self.next()
  }

  class JEnumerationAsScala[A](val self: JEnumeration[A]) extends scala.collection.Iterator[A] {
    def hasNext: Boolean = self.hasMoreElements()
    def next(): A = self.nextElement()
  }

  class JIterableAsScala[A](val self: JIterable[A]) extends scala.collection.Iterable[A] {
    def iterator: scala.collection.Iterator[A] = new JIteratorAsScala[A](self.iterator())
  }

  class JSetAsScala[A](val self: JSet[A]) extends scala.collection.Iterable[A] {
    def iterator: scala.collection.Iterator[A] = new JIteratorAsScala[A](self.iterator())
    def toSet: scala.collection.immutable.Set[A] =
      scala.collection.immutable.Set.fromList(iterator.toList)
  }

  class JIteratorWrap[A](val self: JIterator[A]) {
    def asScala: scala.collection.Iterator[A] = new JIteratorAsScala[A](self)
  }

  class JIterableWrap[A](val self: JIterable[A]) {
    def asScala: scala.collection.Iterable[A] = new JIterableAsScala[A](self)
  }

  class JSetWrap[A](val self: JSet[A]) {
    def asScala: JSetAsScala[A] = new JSetAsScala[A](self)
  }

  class SeqJavaWrap[A](val self: List[A]) {
    def asJava: JList[A] = new JList[A](self)
  }

  class SetJavaWrap[A](val self: scala.collection.immutable.Set[A]) {
    def asJava: JSet[A] = new JSet[A](self.iterator.toList)
  }

  class JEnumerationWrap[A](val self: JEnumeration[A]) {
    def asScala: scala.collection.Iterator[A] = new JEnumerationAsScala[A](self)
  }

  class ArraySeqIterator[A](val arr: Array[A]) extends scala.collection.Iterator[A] {
    private var idx: Int = 0
    def hasNext: Boolean = idx < arr.length
    def next(): A = {
      val v = arr(idx)
      idx = idx + 1
      v
    }
  }
}

package scala.collection.immutable {
  abstract class ArraySeq[+A] {
    def length: Int
    def size: Int = length
    def isEmpty: Boolean = length == 0
    def nonEmpty: Boolean = length != 0
    def apply(i: Int): A
    def toList: List[A]
    def iterator: scala.collection.Iterator[A]
  }

  object ArraySeq {
    final class ofRef[T](val unsafeArray: Array[T]) extends ArraySeq[T] {
      def length: Int = unsafeArray.length
      def apply(i: Int): T = unsafeArray(i)
      def toList: List[T] = {
        var i = unsafeArray.length - 1
        var acc: List[T] = Nil
        while i >= 0 do {
          acc = unsafeArray(i) :: acc
          i = i - 1
        }
        acc
      }
      def iterator: scala.collection.Iterator[T] = new scala.runtime.ArraySeqIterator[T](unsafeArray)
    }

    def empty[A]: ArraySeq[A] = new ofRef[A](new Array[A](0))
  }

  sealed trait LazyList[+A] extends scala.collection.Iterable[A] {
    def isEmpty: Boolean
    def nonEmpty: Boolean = !isEmpty
    def head: A
    def tail: LazyList[A]
    def map[B](f: A => B): LazyList[B] =
      if isEmpty then LazyList.empty
      else LazyList.cons(f(head), () => tail.map(f))
    def filter(p: A => Boolean): LazyList[A] =
      if isEmpty then LazyList.empty
      else if p(head) then LazyList.cons(head, () => tail.filter(p))
      else tail.filter(p)
    def take(n: Int): LazyList[A] =
      if n <= 0 || isEmpty then LazyList.empty
      else LazyList.cons(head, () => tail.take(n - 1))
    def iterator: scala.collection.Iterator[A] = new scala.runtime.ListIterator[A](toList)
    override def toList: List[A] =
      if isEmpty then Nil else head :: tail.toList
  }

  object LazyList extends scala.Serializable {
    private object Empty extends LazyList[Nothing] {
      def isEmpty: Boolean = true
      def head: Nothing = throw new NoSuchElementException("head of empty LazyList")
      def tail: LazyList[Nothing] = throw new UnsupportedOperationException("tail of empty LazyList")
    }

    private final class Cons[A](val h: A, t: () => LazyList[A]) extends LazyList[A] {
      private lazy val cachedTail: LazyList[A] = t()
      def isEmpty: Boolean = false
      def head: A = h
      def tail: LazyList[A] = cachedTail
    }

    def empty[A]: LazyList[A] = Empty
    def cons[A](hd: A, tl: () => LazyList[A]): LazyList[A] = new Cons[A](hd, tl)
    def fromList[A](xs: List[A]): LazyList[A] = xs match {
      case Nil => Empty
      case h :: t => new Cons[A](h, () => fromList(t))
    }
  }
}

package scala.jdk {
  object CollectionConverters extends scala.Serializable {
    def IteratorHasAsScala[A](self: scala.runtime.JIterator[A]): scala.runtime.JIteratorWrap[A] =
      new scala.runtime.JIteratorWrap[A](self)

    def IterableHasAsScala[A](self: scala.runtime.JIterable[A]): scala.runtime.JIterableWrap[A] =
      new scala.runtime.JIterableWrap[A](self)

    def SetHasAsScala[A](self: scala.runtime.JSet[A]): scala.runtime.JSetWrap[A] =
      new scala.runtime.JSetWrap[A](self)

    def SeqHasAsJava[A](self: List[A]): scala.runtime.SeqJavaWrap[A] =
      new scala.runtime.SeqJavaWrap[A](self)

    def SetHasAsJava[A](self: scala.collection.immutable.Set[A]): scala.runtime.SetJavaWrap[A] =
      new scala.runtime.SetJavaWrap[A](self)

    def EnumerationHasAsScala[A](self: scala.runtime.JEnumeration[A]): scala.runtime.JEnumerationWrap[A] =
      new scala.runtime.JEnumerationWrap[A](self)
  }
}
