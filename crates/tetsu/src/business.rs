//! Creating a business with its owner (ADR-0040, ADR-0100), which spans two modules, so it lives in the composition
//! root: Tenancy creates the business, then Identity makes the staff member an email names its owner, if they have
//! joined. Seeding a demo business uses it now, and business signup will. Giving an owner to a business that exists
//! is seeding's own step, never this one's.

use tetsu_identity::{Accounts, Actor, BusinessId, Owning, StaffDirectory};
use tetsu_kernel::Address;
use tetsu_tenancy::{NewTenant, TenantId, TenantStore, Tenants};

/// Which module failed, and how.
#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    Tenancy(tetsu_tenancy::Error),
    Identity(tetsu_identity::Error),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tenancy(error) => error.fmt(f),
            Self::Identity(error) => error.fmt(f),
        }
    }
}

/// Creates a business, then makes the staff member `owner` names its owner, if any. It only ever creates: a slug
/// that is taken fails, so no caller, such as business signup, can make anyone the owner of a business that exists.
///
/// # Errors
/// Fails with Tenancy's [`tetsu_tenancy::Error::SlugTaken`] for a slug that is taken, or if either module's storage
/// fails, after the business is created if Identity's does.
pub async fn create_with_owner(
    tenants: &Tenants<impl TenantStore>,
    staff: &Accounts<impl StaffDirectory>,
    tenant: &NewTenant,
    owner: Option<&Address>,
    actor: &Actor,
) -> Result<(TenantId, Option<Owning>), Failed> {
    let id = tenants.create(tenant).await.map_err(Failed::Tenancy)?.id();
    let Some(owner) = owner else {
        return Ok((id, None));
    };
    let owning = staff
        .make_owner(BusinessId::new(id.get()), owner, actor)
        .await
        .map_err(Failed::Identity)?;
    Ok((id, Some(owning)))
}
