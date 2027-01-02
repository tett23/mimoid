package scala.collection {
  trait Iterator[+A] {
    def hasNext: Boolean
    def next(): A
    def toList: List[A] = scala.runtime.MapOps.iterToList(this, Nil)
    def collectFirst[B](pf: A => B): Option[B] = scala.runtime.MapOps.iterCollectFirst(this, pf)
    def map[B](f: A => B): Iterator[B] = new scala.runtime.MappedIterator[A, B](this, f)
    def filter(p: A => Boolean): Iterator[A] = new scala.runtime.FilteredIterator[A](this, p)
    def zipWithIndex: Iterator[(A, Int)] = new scala.runtime.ZipWithIndexIterator[A](this)
  }

  trait Iterable[+A] {
    def iterator: Iterator[A]
    def toList: List[A] = iterator.toList
  }
}

package scala.runtime {
  object MapOps {
    def iterToList[A](it: scala.collection.Iterator[A], acc: List[A]): List[A] =
      if it.hasNext then iterToList(it, it.next() :: acc)
      else acc.reverse

    def iterCollectFirst[A, B](it: scala.collection.Iterator[A], pf: A => B): Option[B] = {
      var found: Option[B] = None
      while it.hasNext && found.isEmpty do {
        val item = it.next()
        try {
          found = Some(pf(item))
        } catch {
          case _: MatchError => ()
        }
      }
      found
    }

    def assocGet[K, V](entries: List[(K, V)], key: K): Option[V] = entries match {
      case Nil => None
      case (k, v) :: t => if k == key then Some(v) else assocGet(t, key)
    }

    def assocRemove[K, V](entries: List[(K, V)], key: K): List[(K, V)] = entries match {
      case Nil => Nil
      case (k, v) :: t =>
        if k == key then assocRemove(t, key)
        else (k, v) :: assocRemove(t, key)
    }

    def assocPut[K, V](entries: List[(K, V)], key: K, value: V): List[(K, V)] =
      (key, value) :: assocRemove(entries, key)

    def assocContains[K, V](entries: List[(K, V)], key: K): Boolean = entries match {
      case Nil => false
      case (k, _) :: t => if k == key then true else assocContains(t, key)
    }

    def assocFromList[K, V](entries: List[(K, V)], acc: List[(K, V)]): List[(K, V)] =
      entries match {
        case Nil => acc.reverse
        case (k, v) :: t => assocFromList(t, assocPut(acc, k, v))
      }

    def assocMapValues[K, A, B](entries: List[(K, A)], f: A => B): List[(K, B)] =
      entries match {
        case Nil => Nil
        case (k, v) :: t => (k, f(v)) :: assocMapValues(t, f)
      }

    def dedup[A](xs: List[A], acc: List[A]): List[A] = xs match {
      case Nil => acc.reverse
      case h :: t => if acc.contains(h) then dedup(t, acc) else dedup(t, h :: acc)
    }

    def removeElem[A](xs: List[A], elem: A): List[A] = xs match {
      case Nil => Nil
      case h :: t => if h == elem then removeElem(t, elem) else h :: removeElem(t, elem)
    }

    def iterFromMap[K, V](m: scala.collection.immutable.Map[K, V]): List[(K, V)] =
      m.iterator.toList
  }

  class ListIterator[A](private var cur: List[A]) extends scala.collection.Iterator[A] {
    def hasNext: Boolean = cur match {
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

  class MappedIterator[A, B](private val it: scala.collection.Iterator[A], private val f: A => B)
      extends scala.collection.Iterator[B] {
    def hasNext: Boolean = it.hasNext
    def next(): B = f(it.next())
  }

  class FilteredIterator[A](private val it: scala.collection.Iterator[A], private val p: A => Boolean)
      extends scala.collection.Iterator[A] {
    private var buffered: Option[A] = None

    private def fill(): Unit = {
      while buffered.isEmpty && it.hasNext do {
        val candidate = it.next()
        if p(candidate) then buffered = Some(candidate)
      }
    }

    def hasNext: Boolean = {
      fill()
      buffered.nonEmpty
    }

    def next(): A = {
      fill()
      buffered match {
        case Some(v) =>
          buffered = None
          v
        case None => throw new NoSuchElementException("next on empty iterator")
      }
    }
  }

  class ZipWithIndexIterator[A](private val it: scala.collection.Iterator[A])
      extends scala.collection.Iterator[(A, Int)] {
    private var idx: Int = 0
    def hasNext: Boolean = it.hasNext
    def next(): (A, Int) = {
      val v = it.next()
      val i = idx
      idx = i + 1
      (v, i)
    }
  }

  class SlidingIterator[A](private var cur: List[A], private val size: Int, private var started: Boolean)
      extends scala.collection.Iterator[List[A]] {
    private var remaining: Int = cur.length

    def hasNext: Boolean =
      if !started then remaining > 0
      else remaining >= size

    def next(): List[A] = {
      if !hasNext then throw new NoSuchElementException("next on empty iterator")
      else {
        started = true
        val window = cur.take(size)
        cur = cur.tail
        remaining = remaining - 1
        window
      }
    }
  }
}

package scala.collection.immutable {
  trait Map[K, +V] extends scala.collection.Iterable[(K, V)] {
    def get(key: K): Option[V]
    def iterator: scala.collection.Iterator[(K, V)]
    def updated[V2 >: V](key: K, value: V2): Map[K, V2] =
      new ListMap[K, V2]((key, value) :: scala.runtime.MapOps.assocRemove(iterator.toList, key))
    def removed(key: K): Map[K, V] =
      new ListMap[K, V](scala.runtime.MapOps.assocRemove(iterator.toList, key))
    def +[V2 >: V](kv: (K, V2)): Map[K, V2] = {
      val (k, v) = kv
      updated(k, v)
    }
    def -(key: K): Map[K, V] = removed(key)
    def apply(key: K): V = get(key) match {
      case Some(v) => v
      case None => throw new NoSuchElementException("key not found: " + key)
    }
    def contains(key: K): Boolean = get(key) match {
      case Some(_) => true
      case None => false
    }
    def isEmpty: Boolean = !iterator.hasNext
    def nonEmpty: Boolean = iterator.hasNext
    def size: Int = iterator.toList.length
    def toMap: Map[K, V] = this
    def view: MapView[K, V] = new MapView[K, V](iterator.toList)
  }

  class ListMap[K, +V](val entries: List[(K, V)]) extends Map[K, V] {
    def get(key: K): Option[V] = scala.runtime.MapOps.assocGet(entries, key)
    def iterator: scala.collection.Iterator[(K, V)] = new scala.runtime.ListIterator[(K, V)](entries)
    override def updated[V2 >: V](key: K, value: V2): Map[K, V2] =
      new ListMap[K, V2]((key, value) :: scala.runtime.MapOps.assocRemove(entries, key))
    override def removed(key: K): Map[K, V] =
      new ListMap[K, V](scala.runtime.MapOps.assocRemove(entries, key))
    override def toMap: Map[K, V] = this
  }

  class MapView[K, +V](val entries: List[(K, V)]) {
    def mapValues[B](f: V => B): MapView[K, B] =
      new MapView[K, B](scala.runtime.MapOps.assocMapValues(entries, f))
    def toMap: Map[K, V] = new ListMap[K, V](entries)
    def toList: List[(K, V)] = entries
  }

  object Map {
    def empty[K, V]: Map[K, V] = new ListMap[K, V](Nil)
    def fromList[K, V](entries: List[(K, V)]): Map[K, V] =
      new ListMap[K, V](scala.runtime.MapOps.assocFromList(entries, Nil))
  }

  trait Set[A] extends scala.collection.Iterable[A] {
    def contains(elem: A): Boolean
    def incl(elem: A): Set[A]
    def excl(elem: A): Set[A]
    def +(elem: A): Set[A] = incl(elem)
    def -(elem: A): Set[A] = excl(elem)
    def iterator: scala.collection.Iterator[A]
    def isEmpty: Boolean = !iterator.hasNext
    def nonEmpty: Boolean = iterator.hasNext
    def size: Int = iterator.toList.length
    def toSet: Set[A] = this
  }

  class ListSet[A](val elems: List[A]) extends Set[A] {
    def contains(elem: A): Boolean = elems.contains(elem)
    def incl(elem: A): Set[A] =
      if elems.contains(elem) then this else new ListSet[A](elem :: elems)
    def excl(elem: A): Set[A] =
      new ListSet[A](scala.runtime.MapOps.removeElem(elems, elem))
    def iterator: scala.collection.Iterator[A] = new scala.runtime.ListIterator[A](elems)
    override def toSet: Set[A] = this
  }

  object Set {
    def empty[A]: Set[A] = new ListSet[A](Nil)
    def fromList[A](elems: List[A]): Set[A] =
      new ListSet[A](scala.runtime.MapOps.dedup(elems, Nil))
  }
}

package scala.collection.mutable {
  class Map[K, V](private var entries: List[(K, V)]) extends scala.collection.Iterable[(K, V)] {
    def get(key: K): Option[V] = scala.runtime.MapOps.assocGet(entries, key)
    def apply(key: K): V = get(key) match {
      case Some(v) => v
      case None => throw new NoSuchElementException("key not found: " + key)
    }
    def contains(key: K): Boolean = scala.runtime.MapOps.assocContains(entries, key)
    def put(key: K, value: V): Option[V] = {
      val prev = get(key)
      entries = (key, value) :: scala.runtime.MapOps.assocRemove(entries, key)
      prev
    }
    def update(key: K, value: V): Unit = {
      entries = (key, value) :: scala.runtime.MapOps.assocRemove(entries, key)
    }
    def remove(key: K): Option[V] = {
      val prev = get(key)
      entries = scala.runtime.MapOps.assocRemove(entries, key)
      prev
    }
    def iterator: scala.collection.Iterator[(K, V)] = new scala.runtime.ListIterator[(K, V)](entries)
    def isEmpty: Boolean = entries.isEmpty
    def nonEmpty: Boolean = entries.nonEmpty
    def size: Int = entries.length
    def toMap: scala.collection.immutable.Map[K, V] =
      new scala.collection.immutable.ListMap[K, V](entries)
  }

  object Map {
    def empty[K, V]: Map[K, V] = new Map[K, V](Nil)
    def fromList[K, V](entries: List[(K, V)]): Map[K, V] =
      new Map[K, V](scala.runtime.MapOps.assocFromList(entries, Nil))
  }
}
