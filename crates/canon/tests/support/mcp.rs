//! An in-process MCP session over `canon::mcp_server`, through the kit's
//! harness, against a fixture's data directory and environment.

use canon_core::Env;
use cw_mcp::testing::Harness;
use serde_json::{Value, json};
use std::ffi::OsString;

use super::Fixture;

/// The client name each session's handshake sends.
pub const CLIENT: &str = "test-client";

/// A session after the handshake.
pub struct Session {
    harness: Harness,
    next_id: u64,
}

impl Session {
    /// A session with only `HOME` of the fixture's environment.
    pub fn start(fx: &Fixture) -> Self {
        let env = Env::from_vars([("HOME", fx.home().into_os_string())]);
        Self::with_env(fx, &env)
    }

    /// A session with the environment the fixture gives the binary, `PATH`
    /// replaced by `path` when given: a tool and the command line then run
    /// in the same environment.
    pub fn like_the_binary(fx: &Fixture, path: Option<&OsString>) -> Self {
        let vars: Vec<(OsString, OsString)> = fx
            .command("true")
            .get_envs()
            .filter_map(|(name, value)| {
                let value = match (name.to_str(), path) {
                    (Some("PATH"), Some(path)) => path.clone(),
                    _ => value?.to_os_string(),
                };
                Some((name.to_os_string(), value))
            })
            .collect();
        Self::with_env(fx, &Env::from_vars(vars))
    }

    fn with_env(fx: &Fixture, env: &Env) -> Self {
        let runtime = canon_core::start(env, Some(&fx.root())).unwrap();
        let mut harness = Harness::start(canon::mcp_server(runtime).unwrap()).unwrap();
        harness.initialize(CLIENT).unwrap();
        Self {
            harness,
            next_id: 2,
        }
    }

    pub fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let reply = self
            .harness
            .request(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    /// `tools/call`: the result, or the JSON-RPC error.
    pub fn call(&mut self, name: &str, arguments: &Value) -> Value {
        let reply = self.request("tools/call", &json!({"name": name, "arguments": arguments}));
        reply.get("result").cloned().unwrap_or(reply)
    }

    pub fn tools(&mut self) -> Value {
        self.request("tools/list", &json!({}))["result"]["tools"].clone()
    }

    pub fn close(self) {
        self.harness.close().unwrap().unwrap();
    }
}
