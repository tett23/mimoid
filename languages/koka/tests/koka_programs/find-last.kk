module main
import std/core/sslice
fun show2(m : maybe<sslice>) : string
  match m
    Nothing -> "none"
    Just(s) -> s.before.string ++ "<" ++ s.string ++ ">" ++ s.after.string
fun main()
  println("abcabc".find-last("bc").show2)
  println("abcabc".find-last("x").show2)
  println("abcabc".find-last("").show2)
  println("".find-last("").show2)
  println("".find-last("a").show2)
  println("aaaa".find-last("aa").show2)
  println("abc".find-last("abc").show2)
  println("abc".find-last("abcd").show2)
  println("日本日本語".find-last("日本").show2)
  println("abc".find("").show2)
