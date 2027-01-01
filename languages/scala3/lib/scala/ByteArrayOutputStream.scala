package scala.runtime {
  class ByteArrayOutputStream(initialSize: Int) {
    private var buf: Array[Byte] =
      if initialSize < 0 then
        throw new IllegalArgumentException("Negative initial size: " + initialSize)
      else new Array[Byte](initialSize)
    private var count: Int = 0

    private def ensureCapacity(minCapacity: Int): Unit = {
      if minCapacity > buf.length then {
        val doubled = buf.length * 2
        val newCap = if doubled < minCapacity then minCapacity else doubled
        val next = new Array[Byte](newCap)
        var i = 0
        while i < count do {
          next(i) = buf(i)
          i = i + 1
        }
        buf = next
      }
    }

    def writeByte(b: Int): Unit = {
      ensureCapacity(count + 1)
      buf(count) = b.toByte
      count = count + 1
    }

    def writeBytes(b: Array[Byte]): Unit = {
      val n = b.length
      if n > 0 then {
        ensureCapacity(count + n)
        var i = 0
        while i < n do {
          buf(count + i) = b(i)
          i = i + 1
        }
        count = count + n
      }
    }

    def toByteArray: Array[Byte] = {
      val out = new Array[Byte](count)
      var i = 0
      while i < count do {
        out(i) = buf(i)
        i = i + 1
      }
      out
    }

    def size: Int = count

    def reset(): Unit = {
      count = 0
    }

    def toString: String = {
      var res = ""
      var i = 0
      while i < count do {
        val b0 = buf(i).toInt & 0xff
        if b0 < 0x80 then {
          res = res + __mimoid_scala_code_point_to_str(b0)
          i = i + 1
        } else if (b0 & 0xe0) == 0xc0 && i + 1 < count then {
          val b1 = buf(i + 1).toInt & 0xff
          if (b1 & 0xc0) == 0x80 then {
            val cp = ((b0 & 0x1f) << 6) | (b1 & 0x3f)
            if cp >= 0x80 then {
              res = res + __mimoid_scala_code_point_to_str(cp)
              i = i + 2
            } else {
              res = res + "\uFFFD"
              i = i + 1
            }
          } else {
            res = res + "\uFFFD"
            i = i + 1
          }
        } else if (b0 & 0xf0) == 0xe0 && i + 2 < count then {
          val b1 = buf(i + 1).toInt & 0xff
          val b2 = buf(i + 2).toInt & 0xff
          if (b1 & 0xc0) == 0x80 && (b2 & 0xc0) == 0x80 then {
            val cp = ((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f)
            if cp >= 0x800 && !(cp >= 0xd800 && cp <= 0xdfff) then {
              res = res + __mimoid_scala_code_point_to_str(cp)
              i = i + 3
            } else {
              res = res + "\uFFFD"
              i = i + 1
            }
          } else {
            res = res + "\uFFFD"
            i = i + 1
          }
        } else if (b0 & 0xf8) == 0xf0 && i + 3 < count then {
          val b1 = buf(i + 1).toInt & 0xff
          val b2 = buf(i + 2).toInt & 0xff
          val b3 = buf(i + 3).toInt & 0xff
          if (b1 & 0xc0) == 0x80 && (b2 & 0xc0) == 0x80 && (b3 & 0xc0) == 0x80 then {
            val cp = ((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f)
            if cp >= 0x10000 && cp <= 0x10ffff then {
              res = res + __mimoid_scala_code_point_to_str(cp)
              i = i + 4
            } else {
              res = res + "\uFFFD"
              i = i + 1
            }
          } else {
            res = res + "\uFFFD"
            i = i + 1
          }
        } else {
          res = res + "\uFFFD"
          i = i + 1
        }
      }
      res
    }
  }
}
