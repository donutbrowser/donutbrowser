/**
 * Answers `command` with `reply` in the page, in place of the backend, and
 * keeps the calls in `window.__donutStubbedCalls`.
 */
export async function stubCommand(app, command, reply) {
  await app.execute(
    `const wanted = arguments[0];
     const reply = arguments[1];
     if (!window.__donutOriginalFetch) {
       window.__donutOriginalFetch = window.fetch;
     }
     window.__donutStubbedCalls = window.__donutStubbedCalls ?? [];
     window.__donutStubs = window.__donutStubs ?? {};
     window.__donutStubs[wanted] = reply;
     if (!window.__donutStubInstalled) {
       window.__donutStubInstalled = true;
       window.fetch = function (input, init) {
         const url = String(
           typeof input === "string" ? input : (input && input.url) || "",
         );
         let name = "";
         try {
           name = decodeURIComponent(url.split("/").pop() || "");
         } catch (_error) {
           name = "";
         }
         if (window.__donutStubs[name] !== undefined) {
           let payload = null;
           try {
             payload = JSON.parse((init && init.body) || "null");
           } catch (_error) {
             payload = null;
           }
           window.__donutStubbedCalls.push({ command: name, payload });
           // { __replies: [...] } answers each call with the next reply and
           // keeps the last; { __error: value } rejects the call with value.
           const stub = window.__donutStubs[name];
           let reply = stub;
           if (stub && Array.isArray(stub.__replies)) {
             reply = stub.__replies.length > 1 ? stub.__replies.shift() : stub.__replies[0];
           }
           const failed = Boolean(reply && reply.__error !== undefined);
           return Promise.resolve(
             new Response(JSON.stringify(failed ? reply.__error : reply), {
               status: 200,
               headers: {
                 "content-type": "application/json",
                 "Tauri-Response": failed ? "error" : "ok",
               },
             }),
           );
         }
         return window.__donutOriginalFetch.apply(window, arguments);
       };
     }
     return true;`,
    [command, reply],
  );
}

/** Lets the backend answer again. Returns the calls that were answered here. */
export async function restoreStubs(app) {
  return app.execute(
    `const calls = window.__donutStubbedCalls ?? [];
     if (window.__donutOriginalFetch) {
       window.fetch = window.__donutOriginalFetch;
       delete window.__donutOriginalFetch;
     }
     delete window.__donutStubbedCalls;
     delete window.__donutStubs;
     delete window.__donutStubInstalled;
     return calls;`,
  );
}
