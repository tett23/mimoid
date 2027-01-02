package scala {
  // The collections that `for` goes over (ADR 0315).
  //
  // A `Range` counts its elements, so it ends at the limits of `Int`.
  class Range(val start: Int, val end: Int, val step: Int, val isInclusive: Boolean) {
    // The number of the elements, which can be more than an `Int`.
    val count: Long =
      if step == 0 then throw new IllegalArgumentException("step cannot be 0.")
      else {
        val gap = end.toLong - start.toLong
        val whole = gap / step.toLong
        if start != end && gap > 0L != step > 0 then 0L
        else if isInclusive || gap % step.toLong != 0L then whole + 1L
        else whole
      }

    def by(step: Int): Range = new Range(start, end, step, isInclusive)
    def isEmpty: Boolean = count == 0L
    def nonEmpty: Boolean = count != 0L

    def length: Int =
      if count > 2147483647L then
        throw new IllegalArgumentException(
          "" + start + (if isInclusive then " to " else " until ") + end + " by " + step
            + ": seqs cannot contain more than Int.MaxValue elements.")
      else count.toInt
    def size: Int = length

    // The element at `i`, which is one of the range.
    def at(i: Long): Int = (start.toLong + i * step.toLong).toInt
    def apply(i: Int): Int =
      if i < 0 || i.toLong >= count then
        throw new IndexOutOfBoundsException("" + i + " is out of bounds (min 0, max " + (count - 1L) + ")")
      else at(i.toLong)
    def head: Int =
      if count == 0L then throw new NoSuchElementException("head on empty Range") else start
    def last: Int =
      if count == 0L then throw new NoSuchElementException("last on empty Range") else at(count - 1L)
    def sum: Int =
      if count == 0L then 0 else if count == 1L then start
      else (count * (start.toLong + last.toLong) / 2L).toInt

    def foreach[U](f: Int => U): Unit = scala.runtime.Collections.rangeForeach(this, 0L, f)
    def map[B](f: Int => B): Vector[B] =
      new Vector[B](scala.runtime.Collections.rangeMap(this, 0L, f, Nil))
    def flatMap[B](f: Int => List[B]): Vector[B] =
      new Vector[B](scala.runtime.Collections.rangeFlatMap(this, 0L, f, Nil))
    def withFilter(p: Int => Boolean): RangeFilter = new RangeFilter(this, p)
    def toList: List[Int] = scala.runtime.Collections.rangeList(this, count - 1L, Nil)

    // Whether the elements are the same.
    def sameElements(that: Range): Boolean =
      count == that.count
        && (count == 0L || start == that.start && (count == 1L || step == that.step))
    override def toString: String =
      (if count == 0L then "empty "
      else if (end.toLong - start.toLong) % step.toLong != 0L then "inexact "
      else "") + "Range " + start + (if isInclusive then " to " else " until ") + end
        + (if step == 1 then "" else " by " + step)
  }

  // The elements of a range for which `p` holds. `p` is asked before the function of each element.
  class RangeFilter(val range: Range, val p: Int => Boolean) {
    def foreach[U](f: Int => U): Unit = range.foreach(x => if p(x) then { f(x); () } else ())
    def map[B](f: Int => B): Vector[B] =
      new Vector[B](scala.runtime.Collections.rangeFlatMap(range, 0L, x => if p(x) then f(x) :: Nil else Nil, Nil))
    def flatMap[B](f: Int => List[B]): Vector[B] =
      new Vector[B](scala.runtime.Collections.rangeFlatMap(range, 0L, x => if p(x) then f(x) else Nil, Nil))
    def withFilter(q: Int => Boolean): RangeFilter =
      new RangeFilter(range, x => p(x) && q(x))
  }

  class Vector[A](val items: List[A]) {
    def isEmpty: Boolean = items.isEmpty
    def nonEmpty: Boolean = items.nonEmpty
    def length: Int = items.length
    def size: Int = items.length
    def apply(i: Int): A =
      if i < 0 || i >= items.length then
        throw new IndexOutOfBoundsException(
          "" + i + " is out of bounds (min 0, max " + (items.length - 1) + ")")
      else items(i)
    def head: A = items match {
      case h :: _ => h
      case Nil => throw new NoSuchElementException("empty.head")
    }
    def last: A = items match {
      case h :: t => scala.runtime.Collections.lastOf(h, t)
      case Nil => throw new NoSuchElementException("empty.tail")
    }
    def foreach[U](f: A => U): Unit = items.foreach(f)
    def map[B](f: A => B): Vector[B] = new Vector[B](items.map(f))
    def flatMap[B](f: A => List[B]): Vector[B] = new Vector[B](items.flatMap(f))
    def withFilter(p: A => Boolean): VectorFilter[A] = new VectorFilter[A](items, p)
    def ++(that: Vector[A]): Vector[A] = new Vector[A](items.concat(that.items))
    def toList: List[A] = items
    def toArray: Array[A] = items.toArray
  }

  class VectorFilter[A](val items: List[A], val p: A => Boolean) {
    def foreach[U](f: A => U): Unit = scala.runtime.Collections.filterForeach(items, p, f)
    def map[B](f: A => B): Vector[B] = new Vector[B](scala.runtime.Collections.filterMap(items, p, f))
    def flatMap[B](f: A => List[B]): Vector[B] =
      new Vector[B](scala.runtime.Collections.filterFlatMap(items, p, f, Nil))
    def withFilter(q: A => Boolean): VectorFilter[A] = new VectorFilter[A](items, x => p(x) && q(x))
  }

  class ListFilter[A](val items: List[A], val p: A => Boolean) {
    def foreach[U](f: A => U): Unit = scala.runtime.Collections.filterForeach(items, p, f)
    def map[B](f: A => B): List[B] = scala.runtime.Collections.filterMap(items, p, f)
    def flatMap[B](f: A => List[B]): List[B] =
      scala.runtime.Collections.filterFlatMap(items, p, f, Nil)
    def withFilter(q: A => Boolean): ListFilter[A] = new ListFilter[A](items, x => p(x) && q(x))
  }

  class OptionFilter[A](val opt: Option[A], val p: A => Boolean) {
    def foreach[U](f: A => U): Unit = opt.filter(p).foreach(f)
    def map[B](f: A => B): Option[B] = opt.filter(p).map(f)
    def flatMap[B](f: A => Option[B]): Option[B] = opt.filter(p).flatMap(f)
    def withFilter(q: A => Boolean): OptionFilter[A] = new OptionFilter[A](opt, x => p(x) && q(x))
  }

  class ArrayFilter[A](val items: Array[A], val p: A => Boolean) {
    def foreach[U](f: A => U): Unit = items.foreach(x => if p(x) then { f(x); () } else ())
    def withFilter(q: A => Boolean): ArrayFilter[A] = new ArrayFilter[A](items, x => p(x) && q(x))
  }
}

package scala.runtime {
  object Collections {
    def rangeForeach[U](r: Range, i: Long, f: Int => U): Unit =
      if i < r.count then {
        f(r.at(i))
        rangeForeach(r, i + 1L, f)
      } else ()

    def rangeMap[B](r: Range, i: Long, f: Int => B, acc: List[B]): List[B] =
      if i < r.count then rangeMap(r, i + 1L, f, f(r.at(i)) :: acc) else acc.reverse

    def rangeFlatMap[B](r: Range, i: Long, f: Int => List[B], acc: List[B]): List[B] =
      if i < r.count then rangeFlatMap(r, i + 1L, f, before(f(r.at(i)), acc)) else acc.reverse

    def rangeList(r: Range, i: Long, acc: List[Int]): List[Int] =
      if i < 0L then acc else rangeList(r, i - 1L, r.at(i) :: acc)

    // The elements of `xs` in reverse, before `acc`.
    def before[A](xs: List[A], acc: List[A]): List[A] = xs match {
      case h :: t => before(t, h :: acc)
      case Nil => acc
    }

    def lastOf[A](x: A, xs: List[A]): A = xs match {
      case h :: t => lastOf(h, t)
      case Nil => x
    }

    def optionList[A](opt: Option[A]): List[A] = opt.toList

    def filterForeach[A, U](xs: List[A], p: A => Boolean, f: A => U): Unit = xs match {
      case h :: t =>
        if p(h) then { f(h); () } else ()
        filterForeach(t, p, f)
      case Nil => ()
    }

    def filterMap[A, B](xs: List[A], p: A => Boolean, f: A => B): List[B] =
      filterFlatMap(xs, p, x => f(x) :: Nil, Nil)

    def filterFlatMap[A, B](xs: List[A], p: A => Boolean, f: A => List[B], acc: List[B]): List[B] =
      xs match {
        case h :: t => filterFlatMap(t, p, f, if p(h) then before(f(h), acc) else acc)
        case Nil => acc.reverse
      }

    private def arrayForeach[A, U](xs: Array[A], i: Int, f: A => U): Unit =
      if i < xs.length then {
        f(xs(i))
        arrayForeach(xs, i + 1, f)
      } else ()

    // The UTF-16 units of the UTF-8 bytes of `s` from `i` on.
    private def stringForeach[U](s: String, i: Int, f: Char => U): Unit =
      if i < s.length then {
        val a = __mimoid_scala_byte(s, i)
        val size = if a < 128 then 1 else if a < 224 then 2 else if a < 240 then 3 else 4
        val b = if size > 1 then __mimoid_scala_byte(s, i + 1) & 63 else 0
        val c = if size > 2 then __mimoid_scala_byte(s, i + 2) & 63 else 0
        if size == 1 then { f(a.toChar); () }
        else if size == 2 then { f(((a & 31) << 6 | b).toChar); () }
        else if size == 3 then { f(((a & 15) << 12 | b << 6 | c).toChar); () }
        else {
          val d = __mimoid_scala_byte(s, i + 3) & 63
          val rest = ((a & 7) << 18 | b << 12 | c << 6 | d) - 65536
          f((55296 + (rest >> 10)).toChar)
          f((56320 + (rest & 1023)).toChar)
          ()
        }
        stringForeach(s, i + size, f)
      } else ()

    def stringItems(s: String): List[Char] = {
      var items: List[Char] = Nil
      stringForeach(s, 0, c => items = c :: items)
      items.reverse
    }

    // The sums, by the type of the elements.
    def sumByte(xs: List[Byte]): Byte = xs.foldLeft(0)((a, x) => a + x).toByte
    def sumShort(xs: List[Short]): Short = xs.foldLeft(0)((a, x) => a + x).toShort
    def sumChar(xs: List[Char]): Char = xs.foldLeft(0)((a, x) => a + x).toChar
    def sumInt(xs: List[Int]): Int = xs.foldLeft(0)((a, x) => a + x)
    def sumLong(xs: List[Long]): Long = xs.foldLeft(0L)((a, x) => a + x)
    def sumFloat(xs: List[Float]): Float = xs.foldLeft(0.0f)((a, x) => a + x)
    def sumDouble(xs: List[Double]): Double = xs.foldLeft(0.0)((a, x) => a + x)
    def sumBigInt(xs: List[BigInt]): BigInt =
      xs.foldLeft(scala.runtime.Numbers.bigInt(0L))((a, x) => a + x)

    extension [A](xs: List[A]) {
      def withFilter(p: A => Boolean): ListFilter[A] = new ListFilter[A](xs, p)
      def last: A = xs match {
        case h :: t => lastOf(h, t)
        case Nil => throw new NoSuchElementException("last of empty list")
      }
      def toList: List[A] = xs
    }

    extension [A](opt: Option[A]) {
      def withFilter(p: A => Boolean): OptionFilter[A] = new OptionFilter[A](opt, p)
    }

    extension [A](xs: Array[A]) {
      def foreach[U](f: A => U): Unit = arrayForeach(xs, 0, f)
      def withFilter(p: A => Boolean): ArrayFilter[A] = new ArrayFilter[A](xs, p)
    }

    extension (s: String) {
      def foreach[U](f: Char => U): Unit = stringForeach(s, 0, f)
      def withFilter(p: Char => Boolean): ListFilter[Char] = new ListFilter[Char](stringItems(s), p)
    }

    extension (n: Int) {
      def to(end: Int): Range = new Range(n, end, 1, true)
      def until(end: Int): Range = new Range(n, end, 1, false)
      def max(that: Int): Int = if n < that then that else n
      def min(that: Int): Int = if that < n then that else n
    }
  }
}
