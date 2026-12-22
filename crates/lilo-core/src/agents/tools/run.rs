//! Several calls in one: a list of them, or a program that makes them.
use super::{
    Answer, Content, ToolError, Value, object,
    page::take,
    server::{Call, Desk},
    string, value,
};
use std::time::Instant;

const MOST: usize = 200;

/// The program's side: `tool(name, input)` queues a call and `next()` waits for one, or for the program's end.
const PROGRAM: &str = "(() => {
  const queue = [], waiting = new Map()
  let wake, end, last = 0
  const say = item => { queue.push(item); wake?.() }
  globalThis.next = async () => {
    while (!queue.length && !end) await new Promise(done => { wake = done })
    return queue.shift() ?? end
  }
  globalThis.answer = (id, failed, text) => {
    const [resolve, reject] = waiting.get(id)
    waiting.delete(id)
    failed ? reject(new Error(text)) : resolve(text)
  }
  const tool = (name, input = {}) => new Promise((resolve, reject) => {
    waiting.set(++last, [resolve, reject])
    say({ id: last, name, input })
  })
  const program = async () => { CODE
  }
  program().then(
    value => { end = { said: value === undefined ? 'undefined' : typeof value === 'string' ? value : JSON.stringify(value, null, 2) } },
    error => { end = { failed: String(error?.message ?? error) } }
  ).then(() => wake?.())
})()";

fn texts(answer: Vec<Content>) -> String {
    let texts = answer.into_iter().filter_map(|content| match content {
        Content::Text(text) => Some(text),
        Content::Image(..) => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

pub fn batch(call: &Call, desk: &dyn Desk) -> Answer {
    let mut done = Vec::new();
    let actions = call.arguments.get("actions").and_then(Value::as_array);
    for (at, action) in actions.unwrap_or_default().iter().enumerate() {
        let tool = string(action, "name").unwrap_or_default();
        if tool == "browser_batch" {
            return Err(ToolError::new("browser_batch cannot be nested"));
        }
        call.check()?;
        let input = action.get("input").cloned();
        match desk.call(&call.step(tool, input.unwrap_or_else(|| object! {}))) {
            Ok(answer) => done.extend(answer),
            Err(mut error) => {
                error.message = format!(
                    "{}\nAction {} ({tool}) failed: {}",
                    texts(done),
                    at + 1,
                    error.message
                );
                return Err(error);
            }
        }
    }
    Ok(done)
}

/// Runs `code` in a blank page of its own: a runaway loop stalls that page alone, gone when the run ends.
pub fn program(call: &Call, desk: &dyn Desk) -> Answer {
    let code = call.text("code").unwrap_or_default();
    let page = desk.blank()?;
    let left = || call.deadline.saturating_duration_since(Instant::now());
    let mut calls = 0;
    let mut last = ToolError::default();
    let ends = |error: String, calls: usize, last: ToolError| {
        Err(ToolError {
            message: format!("{error}\n({calls} tool calls)"),
            ..last
        })
    };
    if let Err(error) = page.evaluate(&PROGRAM.replace("CODE", code), left()) {
        return ends(error.message, calls, last);
    }
    loop {
        call.check()?;
        let mut next = page.evaluate("next()", left())?;
        if let Some(said) = string(&next, "said") {
            return Content::text(format!("{said}\n({calls} tool calls)"));
        }
        if let Some(failed) = string(&next, "failed") {
            return ends(failed.to_owned(), calls, last);
        }
        let input = take(&mut next, "input");
        let tool = string(&next, "name").unwrap_or_default();
        calls += 1;
        let answer = if tool == "run" {
            Err(ToolError::new("run cannot be nested"))
        } else if calls > MOST {
            Err(ToolError::new(format!(
                "run is capped at {MOST} tool calls: split the work into several runs"
            )))
        } else {
            desk.call(&call.step(tool, input))
        };
        let (failed, text) = match answer {
            Ok(answer) => (false, texts(answer)),
            Err(error) => {
                let text = error.message.clone();
                if error.code.is_some() {
                    last = error;
                }
                (true, text)
            }
        };
        let id = next.get("id").and_then(Value::as_i64).unwrap_or_default();
        let text = value::text(&value::ToJson::json(text));
        page.evaluate(&format!("answer({id}, {failed}, {text})"), left())?;
    }
}
