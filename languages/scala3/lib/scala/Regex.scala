package scala.runtime {
  sealed trait RxAst
  case class RxEmpty() extends RxAst
  case class RxAnchorStart() extends RxAst
  case class RxAnchorEnd() extends RxAst
  case class RxDot() extends RxAst
  case class RxLit(ch: Int) extends RxAst
  case class RxShort(id: Int) extends RxAst
  case class RxClass(negated: Boolean, items: List[(Int, Int, Int)]) extends RxAst
  case class RxSeq(items: List[RxAst]) extends RxAst
  case class RxAlt(alts: List[RxAst]) extends RxAst
  case class RxGroup(slot: Int, body: RxAst) extends RxAst
  case class RxRepeat(body: RxAst, min: Int, max: Int, greedy: Boolean) extends RxAst

  object RxEngine {
    // Opcodes
    val OP_ACCEPT = 0
    val OP_LIT = 1
    val OP_DOT = 2
    val OP_SHORT = 3
    val OP_CLASS = 4
    val OP_START = 5
    val OP_END = 6
    val OP_SPLIT = 7
    val OP_JUMP = 8
    val OP_SAVE = 9

    private def isDigitByte(b: Int): Boolean = b >= 48 && b <= 57
    private def isWordByte(b: Int): Boolean =
      (b >= 48 && b <= 57) || (b >= 65 && b <= 90) || (b >= 97 && b <= 122) || b == 95
    private def isSpaceByte(b: Int): Boolean =
      b == 32 || b == 9 || b == 10 || b == 13 || b == 11 || b == 12

    private def matchShort(id: Int, b: Int): Boolean = id match {
      case 0 => isDigitByte(b)
      case 1 => !isDigitByte(b)
      case 2 => isWordByte(b)
      case 3 => !isWordByte(b)
      case 4 => isSpaceByte(b)
      case _ => !isSpaceByte(b)
    }

    private def matchClassItems(items: List[(Int, Int, Int)], b: Int): Boolean = items match {
      case Nil => false
      case (kind, a, hi) :: t =>
        val hit = if kind == 0 then b >= a && b <= hi else matchShort(a, b)
        if hit then true else matchClassItems(t, b)
    }

    private def matchClass(negated: Boolean, items: List[(Int, Int, Int)], b: Int): Boolean = {
      val hit = matchClassItems(items, b)
      if negated then !hit else hit
    }

    private def parseEscapeByte(ch: Int): (Int, Int) = ch match {
      case 100 => (1, 0) // \d
      case 68  => (1, 1) // \D
      case 119 => (1, 2) // \w
      case 87  => (1, 3) // \W
      case 115 => (1, 4) // \s
      case 83  => (1, 5) // \S
      case 110 => (0, 10) // \n
      case 114 => (0, 13) // \r
      case 116 => (0, 9) // \t
      case _   => (0, ch)
    }

    private class Parser(pat: String) {
      private var pos: Int = 0
      private val len: Int = pat.length
      var numGroups: Int = 0

      private def peek(): Int = if pos < len then __mimoid_scala_byte(pat, pos) else -1
      private def nextByte(): Int = {
        val b = __mimoid_scala_byte(pat, pos)
        pos = pos + 1
        b
      }

      def parse(): RxAst = {
        val ast = parseAlt()
        if pos < len then
          throw new IllegalArgumentException("unexpected trailing character in regex: " + pat)
        ast
      }

      private def parseAlt(): RxAst = {
        val first = parseSeq()
        var alts: List[RxAst] = first :: Nil
        while peek() == 124 do { // '|'
          pos = pos + 1
          alts = parseSeq() :: alts
        }
        alts match {
          case single :: Nil => single
          case _ => RxAlt(alts.reverse)
        }
      }

      private def parseSeq(): RxAst = {
        var items: List[RxAst] = Nil
        var stop = false
        while pos < len && !stop do {
          val c = peek()
          if c == 124 || c == 41 then stop = true // '|' or ')'
          else items = parseQuantified() :: items
        }
        items match {
          case Nil => RxEmpty()
          case single :: Nil => single
          case _ => RxSeq(items.reverse)
        }
      }

      private def parseQuantified(): RxAst = {
        val atom = parseAtom()
        val c = peek()
        if c == 42 || c == 43 || c == 63 then { // '*', '+', '?'
          pos = pos + 1
          val greedy = if peek() == 63 then { pos = pos + 1; false } else true
          val min = if c == 43 then 1 else 0
          val max = if c == 63 then 1 else -1
          RxRepeat(atom, min, max, greedy)
        } else atom
      }

      private def parseAtom(): RxAst = {
        val c = nextByte()
        if c == 94 then RxAnchorStart() // '^'
        else if c == 36 then RxAnchorEnd() // '$'
        else if c == 46 then RxDot() // '.'
        else if c == 91 then parseClass() // '['
        else if c == 40 then { // '('
          val nonCap = pos + 1 < len && __mimoid_scala_byte(pat, pos) == 63 && __mimoid_scala_byte(pat, pos + 1) == 58
          val grpIdx = if nonCap then { pos = pos + 2; -1 } else { numGroups = numGroups + 1; numGroups }
          val body = parseAlt()
          if peek() != 41 then
            throw new IllegalArgumentException("unterminated group in regex: " + pat)
          pos = pos + 1
          if grpIdx < 0 then body else RxGroup(grpIdx, body)
        } else if c == 92 then { // '\\'
          if pos >= len then
            throw new IllegalArgumentException("trailing backslash in regex: " + pat)
          val esc = nextByte()
          val (kind, code) = parseEscapeByte(esc)
          if kind == 1 then RxShort(code) else RxLit(code)
        } else if c == 42 || c == 43 || c == 63 then {
          throw new IllegalArgumentException("dangling quantifier in regex: " + pat)
        } else RxLit(c)
      }

      private def readClassAtom(): (Int, Int) = {
        val c = nextByte()
        if c == 92 then {
          if pos >= len then
            throw new IllegalArgumentException("unterminated character class in regex: " + pat)
          parseEscapeByte(nextByte())
        } else (0, c)
      }

      private def parseClass(): RxAst = {
        val negated = if peek() == 94 then { pos = pos + 1; true } else false
        var items: List[(Int, Int, Int)] = Nil
        var first = true
        while pos < len && (first || peek() != 93) do {
          first = false
          val (kind, code) = readClassAtom()
          if kind == 1 then {
            items = (1, code, 0) :: items
          } else if peek() == 45 && pos + 1 < len && __mimoid_scala_byte(pat, pos + 1) != 93 then {
            pos = pos + 1 // '-'
            val (k2, hi) = readClassAtom()
            if k2 != 0 || hi < code then
              throw new IllegalArgumentException("invalid character class range in regex: " + pat)
            items = (0, code, hi) :: items
          } else {
            items = (0, code, code) :: items
          }
        }
        if peek() != 93 then
          throw new IllegalArgumentException("unterminated character class in regex: " + pat)
        pos = pos + 1
        RxClass(negated, items.reverse)
      }
    }

    class Program(
      val ops: Array[Int],
      val arg1: Array[Int],
      val arg2: Array[Int],
      val classes: Array[(Boolean, List[(Int, Int, Int)])],
      val entry: Int,
      val numGroups: Int,
      val nStates: Int,
    ) {
      private val nSlots: Int = (numGroups + 1) * 2

      private def copySlots(src: Array[Int], sOff: Int, dst: Array[Int], dOff: Int): Unit = {
        var i = 0
        while i < nSlots do {
          dst(dOff + i) = src(sOff + i)
          i = i + 1
        }
      }

      private def addThread(
        list: Array[Int],
        lenBox: Array[Int],
        added: Array[Int],
        gen: Int,
        slots: Array[Int],
        inSlots: Array[Int],
        pc: Int,
        pos: Int,
        inputLen: Int,
      ): Unit = {
        if added(pc) == gen then ()
        else {
          added(pc) = gen
          val op = ops(pc)
          if op == OP_JUMP then {
            addThread(list, lenBox, added, gen, slots, inSlots, arg1(pc), pos, inputLen)
          } else if op == OP_SPLIT then {
            addThread(list, lenBox, added, gen, slots, inSlots, arg1(pc), pos, inputLen)
            addThread(list, lenBox, added, gen, slots, inSlots, arg2(pc), pos, inputLen)
          } else if op == OP_START then {
            if pos == 0 then
              addThread(list, lenBox, added, gen, slots, inSlots, arg1(pc), pos, inputLen)
          } else if op == OP_END then {
            if pos == inputLen then
              addThread(list, lenBox, added, gen, slots, inSlots, arg1(pc), pos, inputLen)
          } else if op == OP_SAVE then {
            val sl = arg1(pc)
            val prev = inSlots(sl)
            inSlots(sl) = pos
            addThread(list, lenBox, added, gen, slots, inSlots, arg2(pc), pos, inputLen)
            inSlots(sl) = prev
          } else {
            val idx = lenBox(0)
            lenBox(0) = idx + 1
            list(idx) = pc
            copySlots(inSlots, 0, slots, pc * nSlots)
          }
        }
      }

      private def matchesInst(pc: Int, b: Int): Boolean = {
        val op = ops(pc)
        if op == OP_LIT then b == arg1(pc)
        else if op == OP_DOT then b != 10 && b != 13
        else if op == OP_SHORT then matchShort(arg1(pc), b)
        else if op == OP_CLASS then {
          val (neg, items) = classes(arg1(pc))
          matchClass(neg, items, b)
        } else false
      }

      def matchFull(input: String): Option[List[String]] = {
        val inputLen = input.length
        var clist = new Array[Int](nStates)
        var nlist = new Array[Int](nStates)
        var cslots = new Array[Int](nStates * nSlots)
        var nslots = new Array[Int](nStates * nSlots)
        val added = new Array[Int](nStates)
        val tslots = new Array[Int](nSlots)
        val initSlots = new Array[Int](nSlots)
        val bestSlots = new Array[Int](nSlots)
        var i = 0
        while i < nSlots do {
          initSlots(i) = -1
          bestSlots(i) = -1
          i = i + 1
        }
        var gen = 1
        val clenBox = new Array[Int](1)
        val nlenBox = new Array[Int](1)
        addThread(clist, clenBox, added, gen, cslots, initSlots, entry, 0, inputLen)

        var pos = 0
        while pos < inputLen && clenBox(0) > 0 do {
          val b = __mimoid_scala_byte(input, pos)
          gen = gen + 1
          nlenBox(0) = 0
          val clen = clenBox(0)
          var j = 0
          while j < clen do {
            val pc = clist(j)
            if matchesInst(pc, b) then {
              copySlots(cslots, pc * nSlots, tslots, 0)
              val nextPc = if ops(pc) == OP_DOT then arg1(pc) else arg2(pc)
              addThread(nlist, nlenBox, added, gen, nslots, tslots, nextPc, pos + 1, inputLen)
            }
            j = j + 1
          }
          val tmpList = clist; clist = nlist; nlist = tmpList
          val tmpSlots = cslots; cslots = nslots; nslots = tmpSlots
          clenBox(0) = nlenBox(0)
          pos = pos + 1
        }

        if pos != inputLen then None
        else {
          var matched = false
          val clen = clenBox(0)
          var j = 0
          while j < clen && !matched do {
            val pc = clist(j)
            if ops(pc) == OP_ACCEPT then {
              copySlots(cslots, pc * nSlots, bestSlots, 0)
              matched = true
            }
            j = j + 1
          }
          if !matched then None
          else {
            var groups: List[String] = Nil
            var g = numGroups
            while g >= 1 do {
              val gs = bestSlots(g * 2)
              val ge = bestSlots(g * 2 + 1)
              val s = if gs >= 0 && ge >= gs then __mimoid_scala_slice(input, gs, ge - gs) else null
              groups = s :: groups
              g = g - 1
            }
            Some(groups)
          }
        }
      }
    }

    private class Compiler {
      private var cap: Int = 64
      private var ops: Array[Int] = new Array[Int](cap)
      private var arg1: Array[Int] = new Array[Int](cap)
      private var arg2: Array[Int] = new Array[Int](cap)
      private var count: Int = 0
      private var classList: List[(Boolean, List[(Int, Int, Int)])] = Nil
      private var classCount: Int = 0

      private def ensure(idx: Int): Unit = {
        if idx >= cap then {
          val ncap = cap * 2
          val nOps = new Array[Int](ncap)
          val nArg1 = new Array[Int](ncap)
          val nArg2 = new Array[Int](ncap)
          var i = 0
          while i < count do {
            nOps(i) = ops(i)
            nArg1(i) = arg1(i)
            nArg2(i) = arg2(i)
            i = i + 1
          }
          ops = nOps
          arg1 = nArg1
          arg2 = nArg2
          cap = ncap
        }
      }

      private def emit(op: Int, a1: Int, a2: Int): Int = {
        val idx = count
        ensure(idx)
        ops(idx) = op
        arg1(idx) = a1
        arg2(idx) = a2
        count = idx + 1
        idx
      }

      private def addClass(neg: Boolean, items: List[(Int, Int, Int)]): Int = {
        val idx = classCount
        classCount = idx + 1
        classList = (neg, items) :: classList
        idx
      }

      private def emitSeq(items: List[RxAst], next: Int): Int = items match {
        case Nil => next
        case h :: t => compileAst(h, emitSeq(t, next))
      }

      private def emitAlts(alts: List[RxAst], next: Int): Int = alts match {
        case Nil => next
        case single :: Nil => compileAst(single, next)
        case h :: t =>
          val l = compileAst(h, next)
          val r = emitAlts(t, next)
          emit(OP_SPLIT, l, r)
      }

      private def compileAst(ast: RxAst, next: Int): Int = ast match {
        case RxEmpty() => next
        case RxAnchorStart() => emit(OP_START, next, 0)
        case RxAnchorEnd() => emit(OP_END, next, 0)
        case RxLit(ch) => emit(OP_LIT, ch, next)
        case RxDot() => emit(OP_DOT, next, 0)
        case RxShort(id) => emit(OP_SHORT, id, next)
        case RxClass(neg, items) => emit(OP_CLASS, addClass(neg, items), next)
        case RxSeq(items) => emitSeq(items, next)
        case RxAlt(alts) => emitAlts(alts, next)
        case RxGroup(slot, body) =>
          val close = emit(OP_SAVE, slot * 2 + 1, next)
          val inner = compileAst(body, close)
          emit(OP_SAVE, slot * 2, inner)
        case RxRepeat(body, min, max, greedy) =>
          if min == 0 && max == 1 then {
            val b = compileAst(body, next)
            if greedy then emit(OP_SPLIT, b, next) else emit(OP_SPLIT, next, b)
          } else if min == 0 && max == -1 then {
            val split = emit(OP_SPLIT, 0, 0)
            val b = compileAst(body, split)
            if greedy then {
              arg1(split) = b
              arg2(split) = next
            } else {
              arg1(split) = next
              arg2(split) = b
            }
            split
          } else if min == 1 && max == -1 then {
            val split = emit(OP_SPLIT, 0, 0)
            val b = compileAst(body, split)
            if greedy then {
              arg1(split) = b
              arg2(split) = next
            } else {
              arg1(split) = next
              arg2(split) = b
            }
            b
          } else next
      }

      def build(ast: RxAst, numGroups: Int): Program = {
        val accept = emit(OP_ACCEPT, 0, 0)
        val saveEnd = emit(OP_SAVE, 1, accept)
        val fullBody = compileAst(ast, saveEnd)
        val startEntry = emit(OP_SAVE, 0, fullBody)
        val clsArr = classList.reverse.toArray
        new Program(ops, arg1, arg2, clsArr, startEntry, numGroups, count)
      }
    }

    def compile(pattern: String): Program = {
      val p = new Parser(pattern)
      val ast = p.parse()
      val c = new Compiler()
      c.build(ast, p.numGroups)
    }
  }
}

package scala.util.matching {
  class Regex(val pattern: String) {
    private val prog: scala.runtime.RxEngine.Program = scala.runtime.RxEngine.compile(pattern)

    def matches(source: String): Boolean = prog.matchFull(source).nonEmpty

    def unapplySeq(target: String): Option[List[String]] = prog.matchFull(target)

    override def toString: String = pattern
  }
}
