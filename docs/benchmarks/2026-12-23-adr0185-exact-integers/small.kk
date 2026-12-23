fun count(i : int, sum : int) : int
  if i > 0 then count(i - 1, sum + i) else sum

fun main()
  println(count(20000000, 0))
