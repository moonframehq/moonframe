//! The list of layers, and sending a request through it.

use {
    crate::{Auth, Error, Request, Response},
    std::sync::{Arc, PoisonError, RwLock},
};

/// One feature of a client.
pub trait Layer: Send + Sync {
    /// Passes `request` on with `next`, more than once or not at all, and
    /// gives its answer back.
    fn handle(&self, request: Request, next: Next) -> Result<Response, Error>;
}

impl<F> Layer for F
where
    F: Fn(Request, Next) -> Result<Response, Error> + Send + Sync,
{
    fn handle(&self, request: Request, next: Next) -> Result<Response, Error> {
        self(request, next)
    }
}

impl<L: Layer + ?Sized> Layer for Arc<L> {
    fn handle(&self, request: Request, next: Next) -> Result<Response, Error> {
        (**self).handle(request, next)
    }
}

/// What makes the request in the end: the network, or a test's stand-in.
pub trait Transport: Send + Sync {
    fn send(&self, request: Request) -> Result<Response, Error>;
}

impl<F> Transport for F
where
    F: Fn(Request) -> Result<Response, Error> + Send + Sync,
{
    fn send(&self, request: Request) -> Result<Response, Error> {
        self(request)
    }
}

#[derive(Clone)]
struct Named {
    name: &'static str,
    layer: Arc<dyn Layer>,
}

/// The layers a request has yet to go through.
#[derive(Clone, Copy)]
pub struct Next<'a> {
    layers: &'a [Named],
    auth: Option<&'a Auth>,
    transport: &'a dyn Transport,
}

impl<'a> Next<'a> {
    /// With no layer left before `transport`: to try a layer by itself.
    pub fn last(transport: &'a dyn Transport) -> Self {
        Self {
            layers: &[],
            auth: None,
            transport,
        }
    }

    pub fn run(self, request: Request) -> Result<Response, Error> {
        let Some((first, layers)) = self.layers.split_first() else {
            return match self.auth {
                Some(auth) => auth.send(request, self.transport),
                None => self.transport.send(request),
            };
        };
        first.layer.handle(request, Self { layers, ..self })
    }
}

pub struct Client {
    /// Replaced whole, so a request keeps the list it started with.
    layers: RwLock<Arc<Vec<Named>>>,
    auth: Option<Auth>,
    transport: Box<dyn Transport>,
}

impl Client {
    /// One that sends no token.
    pub fn new(transport: impl Transport + 'static) -> Self {
        Self {
            layers: RwLock::default(),
            auth: None,
            transport: Box::new(transport),
        }
    }

    /// One whose requests get their token from `auth`, after every layer.
    pub fn signed(transport: impl Transport + 'static, auth: Auth) -> Self {
        Self {
            auth: Some(auth),
            ..Self::new(transport)
        }
    }

    pub fn send(&self, request: Request) -> Result<Response, Error> {
        let layers = self
            .layers
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let next = Next {
            layers: &layers,
            auth: self.auth.as_ref(),
            transport: self.transport.as_ref(),
        };
        next.run(request)
    }

    /// Adds a layer after the others, the nearest to the network. One of that
    /// name goes.
    pub fn push(&self, name: &'static str, layer: impl Layer + 'static) {
        self.change(name, |layers| {
            layers.push(Named {
                name,
                layer: Arc::new(layer),
            });
        });
    }

    /// Adds a layer before the others. One of that name goes.
    pub fn insert_first(&self, name: &'static str, layer: impl Layer + 'static) {
        self.change(name, |layers| {
            layers.insert(0, Named {
                name,
                layer: Arc::new(layer),
            });
        });
    }

    pub fn remove(&self, name: &str) {
        self.change(name, |_| ());
    }

    /// The layers' names, the first to see a request first.
    pub fn names(&self) -> Vec<&'static str> {
        let layers = self.layers.read().unwrap_or_else(PoisonError::into_inner);
        layers.iter().map(|one| one.name).collect()
    }

    /// Replaces the list with one without `name`, then changed by `change`.
    fn change(&self, name: &str, change: impl FnOnce(&mut Vec<Named>)) {
        let mut layers = self.layers.write().unwrap_or_else(PoisonError::into_inner);
        let mut new: Vec<Named> = layers
            .iter()
            .filter(|one| one.name != name)
            .cloned()
            .collect();
        change(&mut new);
        *layers = Arc::new(new);
    }
}
