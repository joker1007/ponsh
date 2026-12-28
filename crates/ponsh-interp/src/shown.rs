//! The text of commands and functions as the shell shows them: `declare -f`, `type` and
//! `jobs`.
//!
//! With the feature `bash-format` they are laid out as bash lays them out. Without it a
//! function is written in the layout of ponsh, and a job as its source has it.

#[cfg(feature = "bash-format")]
pub(crate) use ponsh_bashfmt::{
    and_or_as_bash as and_or, command_as_bash as command, function_as_bash as function,
    pipeline_as_bash as pipeline,
};

#[cfg(not(feature = "bash-format"))]
pub(crate) use as_written::{and_or, command, function, pipeline};

#[cfg(not(feature = "bash-format"))]
mod as_written {
    use ponsh_syntax::ast::{AndOrList, Command, HereDoc, Pipeline};

    pub(crate) use ponsh_syntax::print_function as function;

    /// The source of `pipeline`.
    pub(crate) fn pipeline(pipeline: &Pipeline, _heredocs: &[HereDoc], source: &[u8]) -> Vec<u8> {
        between(&pipeline.first, last_of(pipeline), source)
    }

    /// The source of `list`.
    pub(crate) fn and_or(list: &AndOrList, _heredocs: &[HereDoc], source: &[u8]) -> Vec<u8> {
        let end = list
            .rest
            .last()
            .map_or(&list.first, |(_, pipeline)| pipeline);
        between(&list.first.first, last_of(end), source)
    }

    /// The source of `command`.
    pub(crate) fn command(command: &Command, _heredocs: &[HereDoc], source: &[u8]) -> Vec<u8> {
        between(command, command, source)
    }

    /// The last command of `pipeline`.
    fn last_of(pipeline: &Pipeline) -> &Command {
        pipeline
            .rest
            .last()
            .map_or(&pipeline.first, |(_, command)| command)
    }

    /// The source from the start of `first` to the end of `last`.
    fn between(first: &Command, last: &Command, source: &[u8]) -> Vec<u8> {
        let range = first.span.start as usize..last.span.end as usize;
        source.get(range).unwrap_or_default().to_vec()
    }
}
