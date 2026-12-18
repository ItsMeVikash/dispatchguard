# Native Python boundary

## Purpose

Specify the walking-skeleton Python callable path and its native error and panic boundary.

## Requirements

### Requirement: Python callable execution crosses a thin native boundary
The Python layer SHALL serialize arguments once as strict JSON bytes and pass them through thin PyO3 bindings. The Rust core SHALL own validation, state, retry, guard, permit, and journal semantics. Native disk operations SHALL release the GIL and SHALL run off the asyncio event loop if called by an async-facing API.

#### Scenario: Valid synchronous callable completes
- **WHEN** an authorized synchronous callable returns a definitive result
- **THEN** the invocation reports `SUCCEEDED` through the Python API

#### Scenario: Invalid numeric or duplicate-key JSON is rejected
- **WHEN** arguments contain NaN, Infinity, duplicate keys, or an integer beyond the IEEE-754 safe range that was not supplied as a string
- **THEN** the request is rejected before dispatch and the callable invocation count is zero

#### Scenario: Journal commit runs through an async-facing API
- **WHEN** an async-facing host call requires a durable journal commit
- **THEN** the commit occurs without holding the GIL or blocking the event loop

### Requirement: Native errors and panics do not escape unsafely
The binding SHALL map core errors to stable Python exception classes and codes without exposing raw arguments or results. Every native entry point SHALL contain Rust panics. A panic before `DISPATCHING` SHALL fail closed; a panic after `DISPATCHING` SHALL preserve an unknown effectful outcome. The host process SHALL not abort.

#### Scenario: Panic before durable dispatch
- **WHEN** a panic is injected before `DISPATCHING` is committed
- **THEN** Python receives a typed error, the target invocation count is zero, and the host process remains alive

#### Scenario: Panic after durable dispatch
- **WHEN** a panic is injected after `DISPATCHING` is committed for an effectful call
- **THEN** Python receives an explicit unknown outcome, unsafe retry is denied, and the host process remains alive

#### Scenario: Core error crosses the binding
- **WHEN** the core rejects an invocation
- **THEN** Python receives a stable typed exception code without raw argument or result content
