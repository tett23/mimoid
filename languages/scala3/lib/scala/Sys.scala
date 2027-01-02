package scala.sys {
  def error(message: String): Nothing = throw new RuntimeException(message)

  class SystemProperties {
    private var entries: List[(String, String)] = {
      var m: List[(String, String)] = List(
        ("file.separator", "/"),
        ("path.separator", ":"),
        ("line.separator", "\n")
      )
      __mimoid_scala_cwd() match {
        case Some(d) => m = ("user.dir", d) :: m
        case None => ()
      }
      __mimoid_scala_home_dir() match {
        case Some(h) => m = ("user.home", h) :: m
        case None => ()
      }
      __mimoid_scala_env_get("TMPDIR") match {
        case Some(t) => m = ("java.io.tmpdir", t) :: m
        case None => m = ("java.io.tmpdir", "/tmp") :: m
      }
      m
    }

    def get(key: String): Option[String] = scala.runtime.MapOps.assocGet(entries, key)

    def getOrElse(key: String, default: => String): String = get(key) match {
      case Some(v) => v
      case None => default
    }

    def apply(key: String): String = get(key) match {
      case Some(v) => v
      case None => throw new NoSuchElementException("key not found: " + key)
    }

    def contains(key: String): Boolean = scala.runtime.MapOps.assocContains(entries, key)

    def update(key: String, value: String): Unit = {
      entries = scala.runtime.MapOps.assocPut(entries, key, value)
    }

    def +=(kv: (String, String)): SystemProperties = {
      val (k, v) = kv
      update(k, v)
      this
    }

    def -=(key: String): SystemProperties = {
      entries = scala.runtime.MapOps.assocRemove(entries, key)
      this
    }
  }

  object props {
    private lazy val store: SystemProperties = new SystemProperties()

    def get(key: String): Option[String] = store.get(key)
    def getOrElse(key: String, default: => String): String = store.getOrElse(key, default)
    def apply(key: String): String = store.apply(key)
    def contains(key: String): Boolean = store.contains(key)
    def update(key: String, value: String): Unit = store.update(key, value)
    def +=(kv: (String, String)): SystemProperties = {
      store.+=(kv)
      store
    }
    def -=(key: String): SystemProperties = {
      store.-=(key)
      store
    }
  }

  object env {
    def get(key: String): Option[String] = __mimoid_scala_env_get(key)

    def getOrElse(key: String, default: => String): String = get(key) match {
      case Some(v) => v
      case None => default
    }

    def apply(key: String): String = get(key) match {
      case Some(v) => v
      case None => throw new NoSuchElementException("key not found: " + key)
    }

    def contains(key: String): Boolean = get(key).isDefined
  }
}

package scala.runtime {
  object CliArgs {
    private def readFrom(i: Int, acc: List[String]): List[String] =
      __mimoid_scala_arg_into(i) match {
        case Some(arg) => readFrom(i + 1, arg :: acc)
        case None => acc.reverse
      }

    def cliArgs(): Array[String] = readFrom(1, Nil).toArray
  }
}
