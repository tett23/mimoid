package scala.runtime {
  trait Writer {
    def writeStr(s: String): Unit
    def flush(): Unit
    def close(): Unit
  }

  class OutputStreamWriter(val out: ByteArrayOutputStream) extends Writer {
    def writeStr(s: String): Unit = {
      val n = s.length
      var i = 0
      while i < n do {
        out.writeByte(__mimoid_scala_byte(s, i))
        i = i + 1
      }
    }
    def flush(): Unit = ()
    def close(): Unit = ()
  }

  class BufferedWriter(val out: Writer) extends Writer {
    def writeStr(s: String): Unit = out.writeStr(s)
    def newLine(): Unit = out.writeStr("\n")
    def flush(): Unit = out.flush()
    def close(): Unit = out.close()
  }

  class PrintWriter(val out: Writer) extends Writer {
    def writeStr(s: String): Unit = out.writeStr(s)
    def printStr(s: String): Unit = out.writeStr(s)
    def printlnEmpty(): Unit = { out.writeStr("\n"); out.flush() }
    def printlnStr(s: String): Unit = { out.writeStr(s); out.writeStr("\n"); out.flush() }
    def flush(): Unit = out.flush()
    def close(): Unit = out.close()
  }

  class AtomicLong(initialValue: Long) {
    private var value: Long = initialValue
    def get(): Long = value
    def set(newValue: Long): Unit = { value = newValue }
    def lazySet(newValue: Long): Unit = { value = newValue }
    def getAndSet(newValue: Long): Long = {
      val prev = value
      value = newValue
      prev
    }
    def getAndIncrement(): Long = {
      val prev = value
      value = value + 1L
      prev
    }
    def incrementAndGet(): Long = {
      value = value + 1L
      value
    }
    def getAndDecrement(): Long = {
      val prev = value
      value = value - 1L
      prev
    }
    def decrementAndGet(): Long = {
      value = value - 1L
      value
    }
    def getAndAdd(delta: Long): Long = {
      val prev = value
      value = value + delta
      prev
    }
    def addAndGet(delta: Long): Long = {
      value = value + delta
      value
    }
    def compareAndSet(expect: Long, update: Long): Boolean =
      if value == expect then {
        value = update
        true
      } else false
    def longValue(): Long = value
    def intValue(): Int = value.toInt
    override def toString: String = "" + value
  }

  class ByteBuffer(initBytes: Array[Byte]) {
    private var bytes: Array[Byte] = initBytes
    private var pos: Int = 0
    def position(): Int = pos
    def remaining(): Int = bytes.length - pos
    def getLong(): Long = {
      if pos + 8 > bytes.length then
        throw new IndexOutOfBoundsException("Buffer underflow reading Long")
      val b0 = (bytes(pos).toLong & 0xffL) << 56
      val b1 = (bytes(pos + 1).toLong & 0xffL) << 48
      val b2 = (bytes(pos + 2).toLong & 0xffL) << 40
      val b3 = (bytes(pos + 3).toLong & 0xffL) << 32
      val b4 = (bytes(pos + 4).toLong & 0xffL) << 24
      val b5 = (bytes(pos + 5).toLong & 0xffL) << 16
      val b6 = (bytes(pos + 6).toLong & 0xffL) << 8
      val b7 = bytes(pos + 7).toLong & 0xffL
      pos = pos + 8
      b0 | b1 | b2 | b3 | b4 | b5 | b6 | b7
    }
  }

  object RegexCompat {
    private def quoteLoop(s: String, start: Int, i: Int, n: Int, acc: String): String =
      if i >= n then
        if start == 0 then s
        else if start < n then acc + __mimoid_scala_slice(s, start, n - start)
        else acc
      else {
        val b = __mimoid_scala_byte(s, i)
        if b == 92 || b == 36 then {
          val prefix = if start < i then acc + __mimoid_scala_slice(s, start, i - start) else acc
          val esc = if b == 92 then "\\\\" else "\\$"
          quoteLoop(s, i + 1, i + 1, n, prefix + esc)
        } else quoteLoop(s, start, i + 1, n, acc)
      }

    def quoteReplacement(s: String): String = quoteLoop(s, 0, 0, s.length, "")
  }

  object ThreadCompat {
    def sleep(millis: Long): Unit =
      if millis < 0L then
        throw new IllegalArgumentException("timeout value is negative")
      else if millis > 0L then {
        val maxMillis = 9223372036854775L
        val us = if millis > maxMillis then 9223372036854775807L else millis * 1000L
        __mimoid_scala_sleep_us(us)
      }

    def sleepNanos(millis: Long, nanos: Int): Unit =
      if millis < 0L then
        throw new IllegalArgumentException("timeout value is negative")
      else if nanos < 0 || nanos > 999999 then
        throw new IllegalArgumentException("nanosecond timeout value out of range")
      else if millis > 0L || nanos > 0 then {
        val maxMillis = 9223372036854775L
        val extraUs = (nanos.toLong + 999L) / 1000L
        val us =
          if millis >= maxMillis then 9223372036854775807L
          else millis * 1000L + extraUs
        __mimoid_scala_sleep_us(us)
      }
  }

  class JPath(val raw: String) {
    def toRealPath(): JPath = __mimoid_scala_realpath(raw) match {
      case Some(real) => new JPath(real)
      case None => throw new IOException("No such file or directory: " + raw)
    }

    override def toString: String = raw
  }
}
