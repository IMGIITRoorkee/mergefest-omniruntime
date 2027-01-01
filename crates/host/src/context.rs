//! Who is using the app: the *execution context* of a run.
//!
//! When Omniport runs an app, it will say which person the run is for. For now, `omnirt run
//! --person person.toml` or `--as student` supplies a made-up person for testing. Either way
//! the context only reaches the app one data point at a time, through
//! `omnirt.data_point_get`, and only for data points the run was granted. An app never sees
//! the whole context.
//!
//! The context is whatever the host says it is. omnirt doesn't check who anyone is: proving
//! that is the job of whoever runs the app, such as Omniport after a user has logged in.

use omnirt_manifest::Capability;

/// What the host knows about one run, beyond the app itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExecutionContext {
    /// The person using the app, if there is one.
    pub person: Option<Person>,
}

impl ExecutionContext {
    /// A context for `person`.
    pub fn for_person(person: Person) -> Self {
        Self {
            person: Some(person),
        }
    }

    /// The value of a data point, or `None` if there is no person or they don't have it.
    /// This doesn't check grants: `omnirt.data_point_get` does that first.
    pub fn data_point(&self, data_point: Capability) -> Option<&str> {
        let person = self.person.as_ref()?;
        match data_point {
            Capability::PersonFullName => Some(&person.full_name),
            Capability::Storage | Capability::Clock | Capability::Network => None,
        }
    }
}

/// The person using the app. The fields follow Omniport's names for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    /// Data point `person.full_name`, e.g. "Rahul Sharma".
    pub full_name: String,
    /// Data point `student.enrolment_number`, for students. Not yet given to apps.
    pub enrolment_number: Option<String>,
    /// Omniport role names, e.g. `Student` or `FacultyMember`. Not yet given to apps.
    pub roles: Vec<String>,
}
