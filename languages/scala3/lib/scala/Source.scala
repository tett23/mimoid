package scala.runtime {
  class LineIterator(private val content: String) extends scala.collection.Iterator[String] {
    private var pos: Int = 0
    private val len: Int = content.length

    def hasNext: Boolean = pos < len

    def next(): String = {
      if pos >= len then
        throw new NoSuchElementException("next on empty iterator")
      else {
        val start = pos
        while pos < len && __mimoid_scala_byte(content, pos) != 10 && __mimoid_scala_byte(content, pos) != 13 do {
          pos = pos + 1
        }
        val end = pos
        if pos < len then {
          val c = __mimoid_scala_byte(content, pos)
          pos = pos + 1
          if c == 13 && pos < len && __mimoid_scala_byte(content, pos) == 10 then
            pos = pos + 1
        }
        __mimoid_scala_slice(content, start, end - start)
      }
    }
  }
}

package scala.io {
  class BufferedSource(private val content: String) {
    private var closed: Boolean = false

    def getLines(): scala.collection.Iterator[String] =
      new scala.runtime.LineIterator(content)

    def mkString: String = content

    def close(): Unit = {
      closed = true
    }
  }

  object Source {
    def fromFile(name: String): BufferedSource = {
      val sz = __mimoid_scala_file_size(name)
      if sz < 0L then
        throw new FileNotFoundException(name + " (No such file or directory)")
      else if sz == 0L then
        new BufferedSource("")
      else {
        val buf = __mimoid_scala_bytes_new(sz.toInt)
        val n = __mimoid_scala_read_file_into(name, buf, sz)
        if n < 0L then
          throw new IOException("Failed to read file: " + name)
        else if n < sz then
          new BufferedSource(__mimoid_scala_slice(buf, 0, n.toInt))
        else
          new BufferedSource(buf)
      }
    }

    def fromString(s: String): BufferedSource = new BufferedSource(s)
  }
}
