import icon from "./icon.svg";
import { createRoot } from "react-dom/client";
import "./style.css";

function App() {
  return (
    <main className="grid min-h-screen place-content-center justify-items-center bg-slate-950 text-white">
      <img src={icon} width="80" height="80" alt="" />
      <h1 className="mt-5 text-3xl font-semibold tracking-tight">OpenDive</h1>
      <p className="mt-2 text-sm text-teal-200">Desktop preview · Idle</p>
      <p className="mt-6 text-sm text-slate-400">Voice and screen access are off.</p>
    </main>
  );
}

const root = document.getElementById("root");
if (!root) throw new Error("Missing application root");
createRoot(root).render(<App />);
