import { useEffect, useState } from "react";
import { commands } from "@/ipc";

export default function App() {
  const [text, setText] = useState("DJ Set Builder");

  useEffect(() => {
    commands
      .appInfo()
      .then((info) => setText(`DJ Set Builder v${info.version} on ${info.os}`))
      .catch(() => setText("DJ Set Builder (IPC недоступен)"));
  }, []);

  return <div className="flex h-full items-center justify-center text-text">{text}</div>;
}
