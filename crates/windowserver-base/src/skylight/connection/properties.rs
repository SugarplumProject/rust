//! The named properties of a connection, and the application it belongs to.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    GetConnectionProperty, GetConnectionPropertyReply, SetAuxConn, SetConnectionProperty,
};

use crate::Backings;
use crate::limits::{MAX_CONNECTION_PROPERTIES, MAX_CONNECTION_PROPERTY_BYTES};
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;

/// The connection named is the sender's own. No property has a key that is not UTF-8.
impl Handler for GetConnectionProperty {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let client = cx.client;
        let app = cx.app()?;
        if self.connection != client {
            return Err(Reason::OtherConnection(self.connection).with(ReturnCode::CG_FAILURE));
        }
        let key = self.key.as_str();
        let value = key.and_then(|key| app.properties.get(key)).cloned();
        Ok(GetConnectionPropertyReply {
            value: value.unwrap_or_default(),
        })
    }
}

/// On the sender's own connection. Of a key that is not UTF-8 Apple's server makes no string, and answers 1001 before all else.
impl Handler for SetConnectionProperty {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Some(key) = self.key.as_str() else {
            return Err(Reason::PropertyKey(self.key).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        };
        let client = cx.client;
        let app = cx.app()?;
        if self.connection != client {
            return Err(Reason::OtherConnection(self.connection).with(ReturnCode::CG_FAILURE));
        }
        if self.value.len() > MAX_CONNECTION_PROPERTY_BYTES {
            return Err(Reason::Limit("connection property bytes").with(ReturnCode::CG_FAILURE));
        }
        if !app.properties.contains_key(key) && app.properties.len() >= MAX_CONNECTION_PROPERTIES {
            return Err(Reason::Limit("connection properties").with(ReturnCode::CG_FAILURE));
        }
        app.properties.insert(key.to_owned(), self.value);
        Ok(())
    }
}

/// Another connection is part of the sender's application, such as Dock's second one.
impl Handler for SetAuxConn {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let Self {
            process: psn,
            connection: cid,
        } = self;
        if cx.server.connections.application(psn).is_none() {
            return Err(Reason::NoProcess(psn).with(ReturnCode::PROC_NOT_FOUND));
        }
        if cx.server.application_of(cx.client) != Some(psn) {
            return Err(Reason::OtherProcess(psn).with(ReturnCode::CG_INVALID_CONNECTION));
        }
        let aux = cx.server.connections.app_mut(cid);
        let aux = aux.ok_or(Reason::NoConnection(cid).with(ReturnCode::CG_INVALID_CONNECTION))?;
        if aux.psn().is_some_and(|other| other != psn) {
            return Err(Reason::ConnectionOfOtherProcess { cid, psn }
                .with(ReturnCode::CG_INVALID_OPERATION));
        }
        aux.auxiliary_of = Some(psn);
        Ok(())
    }
}
