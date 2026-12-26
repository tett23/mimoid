module main
import std/core/unsafe
fun t(s : string, a : a) : a
  unsafe-total(fn() print(s ++ " "))
  a
fun f(a : int, b : int = t("db", 2), c : int = t("dc", 3)) : string
  a.show ++ " " ++ b.show ++ " " ++ c.show
fun h(a : int, b : int, c : int, d : int) : string
  [a,b,c,d].map(show).join(" ")
struct pt(a : int, b : int = t("Pdb", 7), c : int = t("Pdc", 8))
fun q(p1 : pt) : string
  p1.a.show ++ " " ++ p1.b.show ++ " " ++ p1.c.show
fun main()
  println("| " ++ f(t("a", 1)))
  println("| " ++ f(c = t("c", 30), a = t("a", 1)))
  println("| " ++ f(b = t("b", 20), t("a", 1)))
  println("| " ++ f(t("a", 1), c = t("c", 30)))
  println("| " ++ f(b = t("b", 20), a = t("a", 1)))
  println("| " ++ h(d = t("d", 4), t("1", 1), c = t("c", 3), t("2", 2)))
  println("| " ++ h(t("1", 1), d = t("d", 4), c = t("c", 3), t("2", 2)))
  println("| " ++ h(t("1", 1), t("2", 2), d = t("d", 4), c = t("c", 3)))
  println("| " ++ h(b = t("b", 2), a = t("a", 1), d = t("d", 4), c = t("c", 3)))
  println("| " ++ h(b = 2, t("1", 1), t("2", 3), t("3", 4)))
  println("| " ++ q(Pt(c = t("c", 3), t("1", 1))))
  println("| " ++ q(Pt(b = t("b", 2), a = t("a", 1))))
  println("| " ++ q(Pt(c = t("c", 3), a = t("a", 1))))
  println("| " ++ t("1", 1).f(c = t("c", 30), t("b", 2)))
  fun loc(a : int, b : int, c : int = t("dc", 3)) a.show ++ " " ++ b.show ++ " " ++ c.show
  println("| " ++ loc(b = t("b", 2), t("a", 1)))
  println("| " ++ loc(b = t("b", 2), a = t("a", 1)))
