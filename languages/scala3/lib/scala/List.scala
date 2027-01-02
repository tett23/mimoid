package scala.collection.immutable {
  sealed trait List[+A]

  private def listLength[A](xs: List[A], acc: Int): Int = xs match {
    case Nil => acc
    case _ :: t => listLength(t, acc + 1)
  }

  private def listReverseAcc[A](xs: List[A], acc: List[A]): List[A] = xs match {
    case Nil => acc
    case h :: t => listReverseAcc(t, h :: acc)
  }

  private def listMap[A, B](xs: List[A], f: A => B): List[B] = xs match {
    case Nil => Nil
    case h :: t => f(h) :: listMap(t, f)
  }

  private def listFilter[A](xs: List[A], p: A => Boolean): List[A] = xs match {
    case Nil => Nil
    case h :: t => if p(h) then h :: listFilter(t, p) else listFilter(t, p)
  }

  private def listFoldLeft[A, B](xs: List[A], z: B, op: (B, A) => B): B = xs match {
    case Nil => z
    case h :: t => listFoldLeft(t, op(z, h), op)
  }

  private def listAppend[A](xs: List[A], ys: List[A]): List[A] = xs match {
    case Nil => ys
    case h :: t => h :: listAppend(t, ys)
  }

  private def listExists[A](xs: List[A], p: A => Boolean): Boolean = xs match {
    case Nil => false
    case h :: t => if p(h) then true else listExists(t, p)
  }

  private def listForall[A](xs: List[A], p: A => Boolean): Boolean = xs match {
    case Nil => true
    case h :: t => if p(h) then listForall(t, p) else false
  }

  private def listFind[A](xs: List[A], p: A => Boolean): Option[A] = xs match {
    case Nil => None
    case h :: t => if p(h) then Some(h) else listFind(t, p)
  }

  private def listContains[A](xs: List[A], elem: A): Boolean = xs match {
    case Nil => false
    case h :: t => if h == elem then true else listContains(t, elem)
  }

  private def listForeach[A, U](xs: List[A], f: A => U): Unit = xs match {
    case Nil => ()
    case h :: t =>
      f(h)
      listForeach(t, f)
  }

  private def listTake[A](xs: List[A], n: Int): List[A] =
    if n <= 0 then Nil
    else xs match {
      case Nil => Nil
      case h :: t => h :: listTake(t, n - 1)
    }

  private def listDrop[A](xs: List[A], n: Int): List[A] =
    if n <= 0 then xs
    else xs match {
      case Nil => Nil
      case _ :: t => listDrop(t, n - 1)
    }

  private def listApply[A](xs: List[A], n: Int, wanted: Int): A = xs match {
    case h :: t => if n == 0 then h else listApply(t, n - 1, wanted)
    case Nil => throw new IndexOutOfBoundsException("" + wanted)
  }

  private def listFlatMap[A, B](xs: List[A], f: A => List[B]): List[B] = xs match {
    case Nil => Nil
    case h :: t => listAppend(f(h), listFlatMap(t, f))
  }

  private def listMkStringAcc[A](xs: List[A], sep: String, acc: String): String = xs match {
    case Nil => acc
    case h :: Nil => acc + h
    case h :: t => listMkStringAcc(t, sep, acc + h + sep)
  }

  private def listToArrayFill[A](xs: List[A], arr: Array[A], i: Int): Array[A] = xs match {
    case Nil => arr
    case h :: t =>
      arr(i) = h
      listToArrayFill(t, arr, i + 1)
  }

  private def listZipWithIndex[A](xs: List[A], idx: Int, acc: List[(A, Int)]): List[(A, Int)] =
    xs match {
      case Nil => listReverseAcc(acc, Nil)
      case h :: t => listZipWithIndex(t, idx + 1, (h, idx) :: acc)
    }

  private def listIndexOf[A](xs: List[A], elem: A, idx: Int): Int = xs match {
    case Nil => -1
    case h :: t => if h == elem then idx else listIndexOf(t, elem, idx + 1)
  }

  private def listGroupAdd[A, K](
    entries: List[(K, List[A])],
    key: K,
    value: A,
    acc: List[(K, List[A])],
  ): List[(K, List[A])] = entries match {
    case Nil => listReverseAcc(acc, (key, value :: Nil) :: Nil)
    case (k, vs) :: t =>
      if k == key then listAppend(listReverseAcc(acc, Nil), (k, value :: vs) :: t)
      else listGroupAdd(t, key, value, (k, vs) :: acc)
  }

  private def listGroupReverse[A, K](entries: List[(K, List[A])]): List[(K, List[A])] =
    entries match {
      case Nil => Nil
      case (k, vs) :: t => (k, listReverseAcc(vs, Nil)) :: listGroupReverse(t)
    }

  private def listGroupBy[A, K](
    xs: List[A],
    f: A => K,
    acc: List[(K, List[A])],
  ): List[(K, List[A])] = xs match {
    case Nil => listGroupReverse(acc)
    case h :: t => listGroupBy(t, f, listGroupAdd(acc, f(h), h, Nil))
  }

  private def listSplitAt[A](xs: List[A], n: Int, acc: List[A]): (List[A], List[A]) =
    if n <= 0 then (listReverseAcc(acc, Nil), xs)
    else xs match {
      case Nil => (listReverseAcc(acc, Nil), Nil)
      case h :: t => listSplitAt(t, n - 1, h :: acc)
    }

  private def listMergeBy[A, B](
    xs: List[A],
    ys: List[A],
    f: A => B,
    ord: scala.math.Ordering[B],
    acc: List[A],
  ): List[A] = (xs, ys) match {
    case (Nil, _) => listAppend(listReverseAcc(acc, Nil), ys)
    case (_, Nil) => listAppend(listReverseAcc(acc, Nil), xs)
    case (xh :: xt, yh :: yt) =>
      if ord.compare(f(xh), f(yh)) <= 0 then listMergeBy(xt, ys, f, ord, xh :: acc)
      else listMergeBy(xs, yt, f, ord, yh :: acc)
  }

  private def listSortBy[A, B](
    xs: List[A],
    len: Int,
    f: A => B,
    ord: scala.math.Ordering[B],
  ): List[A] =
    if len <= 1 then xs
    else {
      val half = len / 2
      val (left, right) = listSplitAt(xs, half, Nil)
      listMergeBy(listSortBy(left, half, f, ord), listSortBy(right, len - half, f, ord), f, ord, Nil)
    }

  object List {
    def empty[A]: List[A] = Nil
    def fill[A](n: Int)(elem: => A): List[A] =
      if n <= 0 then Nil else elem :: fill(n - 1)(elem)
  }

  extension [A](xs: List[A]) {
    def isEmpty: Boolean = xs match {
      case Nil => true
      case _ :: _ => false
    }
    def nonEmpty: Boolean = xs match {
      case Nil => false
      case _ :: _ => true
    }
    def head: A = xs match {
      case h :: _ => h
      case Nil => throw new NoSuchElementException("head of empty list")
    }
    def headOption: Option[A] = xs match {
      case h :: _ => Some(h)
      case Nil => None
    }
    def tail: List[A] = xs match {
      case _ :: t => t
      case Nil => throw new UnsupportedOperationException("tail of empty list")
    }
    def length: Int = listLength(xs, 0)
    def size: Int = listLength(xs, 0)
    def reverse: List[A] = listReverseAcc(xs, Nil)
    def map[B](f: A => B): List[B] = listMap(xs, f)
    def foreach[U](f: A => U): Unit = listForeach(xs, f)
    def flatMap[B](f: A => List[B]): List[B] = listFlatMap(xs, f)
    def filter(p: A => Boolean): List[A] = listFilter(xs, p)
    def filterNot(p: A => Boolean): List[A] = listFilter(xs, x => !p(x))
    def reverseIterator: scala.collection.Iterator[A] =
      new scala.runtime.ListIterator[A](listReverseAcc(xs, Nil))
    def foldLeft[B](z: B)(op: (B, A) => B): B = listFoldLeft(xs, z, op)
    def appended(elem: A): List[A] = listAppend(xs, elem :: Nil)
    def :+(elem: A): List[A] = listAppend(xs, elem :: Nil)
    def concat(ys: List[A]): List[A] = listAppend(xs, ys)
    def exists(p: A => Boolean): Boolean = listExists(xs, p)
    def forall(p: A => Boolean): Boolean = listForall(xs, p)
    def find(p: A => Boolean): Option[A] = listFind(xs, p)
    def contains(elem: A): Boolean = listContains(xs, elem)
    def apply(n: Int): A = listApply(xs, n, n)
    def take(n: Int): List[A] = listTake(xs, n)
    def drop(n: Int): List[A] = listDrop(xs, n)
    def mkString(sep: String): String = listMkStringAcc(xs, sep, "")
    def toArray: Array[A] = listToArrayFill(xs, new Array[A](listLength(xs, 0)), 0)
    def sliding(size: Int): scala.collection.Iterator[List[A]] =
      if size <= 0 then throw new IllegalArgumentException("size must be positive")
      else new scala.runtime.SlidingIterator[A](xs, size, false)
    def zipWithIndex: List[(A, Int)] = listZipWithIndex(xs, 0, Nil)
    def indexOf(elem: A): Int = listIndexOf(xs, elem, 0)
    def groupBy[K](f: A => K): scala.collection.immutable.Map[K, List[A]] =
      new scala.collection.immutable.ListMap[K, List[A]](listGroupBy(xs, f, Nil))
    def sortBy[B](f: A => B)(using ord: scala.math.Ordering[B]): List[A] =
      listSortBy(xs, listLength(xs, 0), f, ord)
  }
}
